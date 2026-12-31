//! Schedule homogeneous waves, forwarding only rows with new lane bits.

use crate::kernel::{Graph, Runner};
use crate::{Error, Profile};
use std::collections::BinaryHeap;

/// One shared adjacency index. Keep the executor's edge IDs, including parallel
/// links. A self-loop cannot add a bit, and a zero mask never enables a link.
struct Outgoing<'a> {
    graph: &'a Graph,
    offsets: Vec<usize>,
    ids: Vec<usize>,
}

impl<'a> Outgoing<'a> {
    fn new(graph: &'a Graph) -> Self {
        let links = graph
            .links
            .iter()
            .enumerate()
            .filter(|(_, link)| link.from != link.to && link.platforms != 0);
        let mut offsets = vec![0; graph.units + 1];
        for (_, link) in links.clone() {
            offsets[link.from + 1] += 1;
        }
        for i in 0..graph.units {
            offsets[i + 1] += offsets[i];
        }
        let mut cursor = offsets[..graph.units].to_vec();
        let mut ids = vec![0; offsets[graph.units]];
        for (id, link) in links {
            ids[cursor[link.from]] = id;
            cursor[link.from] += 1;
        }
        Self {
            graph,
            offsets,
            ids,
        }
    }

    fn from(&self, unit: usize) -> &[usize] {
        &self.ids[self.offsets[unit]..self.offsets[unit + 1]]
    }
}

struct Frame {
    unit: usize,
    next: usize,
    low: usize,
}

/// Iterative Tarjan workspace, shared by all searches. Each search stays on
/// one side, so the package number indexes its active stack positions.
struct Search {
    position: Vec<usize>,
    open: Vec<usize>,
    stack: Vec<Frame>,
}

impl Search {
    fn enter(&mut self, unit: usize) {
        self.open.push(unit);
        let low = self.open.len();
        self.position[unit / 2] = low;
        self.stack.push(Frame { unit, next: 0, low });
    }
}

/// Each SCC gets a contiguous range of positive ranks, sinks first. Zero
/// means unvisited outside a search. A completed set is closed under enabled
/// edges on this side, so later searches stop at it without changing ranks.
#[derive(Default)]
struct Order {
    ranks: Vec<usize>,
    count: usize,
}

impl Order {
    fn rank(&mut self, unit: usize, p: Profile, out: &Outgoing<'_>, search: &mut Search) -> usize {
        if self.ranks.is_empty() {
            self.ranks.resize(out.graph.units / 2, 0);
        }
        if self.ranks[unit / 2] != 0 {
            return self.ranks[unit / 2];
        }

        search.enter(unit);
        while let Some(frame) = search.stack.last_mut() {
            if let Some(&id) = out.from(frame.unit).get(frame.next) {
                frame.next += 1;
                let link = out.graph.links[id];
                let to = link.to;
                if to % 2 != unit % 2 || self.ranks[to / 2] != 0 || !link.enabled(p) {
                    continue;
                }
                let position = search.position[to / 2];
                if position == 0 {
                    search.enter(to);
                } else {
                    frame.low = frame.low.min(position);
                }
                continue;
            }

            let done = search.stack.pop().unwrap();
            if done.low == search.position[done.unit / 2] {
                // Give earlier discoveries higher priority within the SCC.
                // A long simple cycle then runs in its propagation direction.
                while search.open.len() >= done.low {
                    let member = search.open.pop().unwrap() / 2;
                    self.count += 1;
                    search.position[member] = 0;
                    self.ranks[member] = self.count;
                }
            } else {
                // A non-root still has an open DFS parent.
                let parent = search.stack.last_mut().unwrap();
                parent.low = parent.low.min(done.low);
            }
        }
        self.ranks[unit / 2]
    }
}

/// The only cross-side edges go from host to target. Host SCCs depend only
/// on the host platform. Target SCCs depend only on (target, dev). Cache the
/// former lazily for at most 32 platforms and process one target key at a time.
struct Agenda {
    hosts: [Order; 32],
    target: Order,
    search: Search,
    queued: Vec<bool>,
    ranked: BinaryHeap<(usize, usize)>,
    plain: Vec<usize>,
}

impl Agenda {
    fn new(units: usize) -> Self {
        Self {
            hosts: std::array::from_fn(|_| Order::default()),
            target: Order::default(),
            search: Search {
                position: vec![0; units / 2],
                open: Vec::new(),
                stack: Vec::new(),
            },
            queued: vec![false; units],
            ranked: BinaryHeap::new(),
            plain: Vec::new(),
        }
    }

    fn activate(&mut self, unit: usize, p: Profile, out: &Outgoing<'_>, small: bool) {
        if self.queued[unit] {
            return;
        }
        self.queued[unit] = true;
        if small {
            // With at most two lanes even an unordered worklist visits each
            // row at most twice. Skip indexing descendants behind barriers.
            self.plain.push(unit);
            return;
        }

        let rank = if unit % 2 == 0 {
            self.target.rank(unit, p, out, &mut self.search)
        } else {
            let host = &mut self.hosts[p.host as usize];
            out.graph.units / 2 + host.rank(unit, p, out, &mut self.search)
        };
        self.ranked.push((rank, unit));
    }

    fn pop(&mut self) -> Option<usize> {
        let unit = self
            .plain
            .pop()
            .or_else(|| self.ranked.pop().map(|(_, u)| u))?;
        self.queued[unit] = false;
        Some(unit)
    }
}

/// A queued row has gained at least one bit since its last visit. A visit
/// forwards all its bits, and only a successful send can requeue a row.
/// Thus draining the queue establishes closure even in large cycles. Each
/// visit can be charged to a distinct reached lane at its source: sends <= R.
///
/// Except in small waves, the maximum rank drains each SCC before any of its
/// successors can run. A singleton runs once at most. In a pair, after both
/// rows run, only the first can need another visit. Its new bits came from
/// the second and cannot change it again. Thus sends <= 2F for SCCs of size
/// at most two. Grouping by full profile gives exactly W waves.
///
/// For U units, E links and Q scenarios, extra space is O(U + E + Q) with
/// the fixed platform count. Sorting costs O(Q log Q). Indexing takes
/// O(U + E) per distinct side key at most, independent of wave count.
/// Each visit costs O(log(U + 1) + outdegree + 1), with at most 64 visits
/// per row per wave. All traversal stacks live on the heap.
pub(crate) fn schedule(
    graph: &Graph,
    profiles: &[Profile],
    runner: &mut Runner<'_>,
) -> Result<(), Error> {
    if profiles.is_empty() {
        return Ok(());
    }
    let out = Outgoing::new(graph);
    let mut agenda = Agenda::new(graph.units);
    let mut ids: Vec<_> = (0..profiles.len()).collect();
    let key = |i: usize| (profiles[i].target, profiles[i].dev);
    ids.sort_by_key(|&i| (key(i), profiles[i].host));

    for group in ids.chunk_by(|&a, &b| key(a) == key(b)) {
        agenda.target = Order::default();
        for uniform in group.chunk_by(|&a, &b| profiles[a] == profiles[b]) {
            let p = profiles[uniform[0]];
            for chunk in uniform.chunks(64) {
                let mut wave = runner.open(chunk)?;
                let small = chunk.len() <= 2;
                for &seed in wave.seeds() {
                    agenda.activate(seed, p, &out, small);
                }
                while let Some(unit) = agenda.pop() {
                    for &id in out.from(unit) {
                        let link = graph.links[id];
                        if link.enabled(p) && wave.send(id)? {
                            agenda.activate(link.to, p, &out, small);
                        }
                    }
                }
                wave.finish();
            }
        }
    }
    Ok(())
}
