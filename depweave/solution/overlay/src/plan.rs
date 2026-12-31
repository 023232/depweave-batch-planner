//! Plan waves against a shared, profile-specific dependency projection.
//! A component exports changes only after all of its incoming paths have settled.

use crate::kernel::{Graph, Link, Runner, Wave};
use crate::{Error, Profile};
use std::collections::{BTreeMap, BinaryHeap};

/// Store active link IDs in contiguous rows. IDs still refer to the executor's graph.
struct Rows {
    offsets: Vec<usize>,
    ids: Vec<usize>,
}

impl Rows {
    fn new(graph: &Graph, profile: Profile, key: fn(&Link) -> usize) -> Self {
        let mut offsets = vec![0; graph.units + 1];
        for link in &graph.links {
            if link.enabled(profile) {
                offsets[key(link) + 1] += 1;
            }
        }
        for i in 1..offsets.len() {
            offsets[i] += offsets[i - 1];
        }
        let mut next = offsets[..graph.units].to_vec();
        let mut ids = vec![0; offsets[graph.units]];
        for (id, link) in graph.links.iter().enumerate() {
            if link.enabled(profile) {
                let row = key(link);
                ids[next[row]] = id;
                next[row] += 1;
            }
        }
        Self { offsets, ids }
    }

    fn row(&self, unit: usize) -> &[usize] {
        &self.ids[self.offsets[unit]..self.offsets[unit + 1]]
    }
}

/// Finish a DFS of the transposed graph without using the call stack.
fn reverse_finish(graph: &Graph, profile: Profile) -> Vec<usize> {
    let incoming = Rows::new(graph, profile, |link| link.to);
    let mut seen = vec![false; graph.units];
    let mut order = Vec::with_capacity(graph.units);
    let mut stack = Vec::new();
    for start in 0..graph.units {
        if seen[start] {
            continue;
        }
        seen[start] = true;
        stack.push((start, 0));
        while let Some((unit, cursor)) = stack.last_mut() {
            if let Some(&id) = incoming.row(*unit).get(*cursor) {
                *cursor += 1;
                let next = graph.links[id].from;
                if !seen[next] {
                    seen[next] = true;
                    stack.push((next, 0));
                }
            } else {
                order.push(*unit);
                stack.pop();
            }
        }
    }
    order
}

/// Kosaraju with the reversed pass first gives sinks the smallest ranks.
/// Every cross-component link goes from a larger rank to a smaller one.
fn ranks(graph: &Graph, profile: Profile, outgoing: &Rows) -> Vec<usize> {
    let order = reverse_finish(graph, profile);
    let mut rank = vec![usize::MAX; graph.units];
    let mut stack = Vec::new();
    let mut component = 0;
    for &start in order.iter().rev() {
        if rank[start] != usize::MAX {
            continue;
        }
        rank[start] = component;
        stack.push(start);
        while let Some(unit) = stack.pop() {
            for &id in outgoing.row(unit) {
                let next = graph.links[id].to;
                if rank[next] == usize::MAX {
                    rank[next] = component;
                    stack.push(next);
                }
            }
        }
        component += 1;
    }
    rank
}

/// Recycle the same sparse frontier across waves. No full-graph reset is needed.
struct Frontier {
    ready: BinaryHeap<(usize, usize)>,
    waiting: Vec<bool>,
    collected: Vec<bool>,
    members: Vec<usize>,
}

impl Frontier {
    fn new(units: usize) -> Self {
        Self {
            ready: BinaryHeap::new(),
            waiting: vec![false; units],
            collected: vec![false; units],
            members: Vec::new(),
        }
    }

    fn mark(&mut self, rank: &[usize], unit: usize) {
        if !self.waiting[unit] {
            self.waiting[unit] = true;
            self.ready.push((rank[unit], unit));
        }
    }

    fn run(
        &mut self,
        graph: &Graph,
        outgoing: &Rows,
        rank: &[usize],
        wave: &mut Wave<'_, '_>,
    ) -> Result<(), Error> {
        for &unit in wave.seeds() {
            self.mark(rank, unit);
        }
        while let Some((component, unit)) = self.ready.pop() {
            self.waiting[unit] = false;
            if !self.collected[unit] {
                self.collected[unit] = true;
                self.members.push(unit);
            }
            // Internal changes can reactivate a unit already processed in this wave.
            for &id in outgoing.row(unit) {
                let next = graph.links[id].to;
                if rank[next] == component && wave.send(id)? {
                    self.mark(rank, next);
                }
            }
            if self.ready.peek().is_some_and(|&(r, _)| r == component) {
                continue;
            }

            // No higher rank can become ready again. Export each live row once.
            while let Some(source) = self.members.pop() {
                self.collected[source] = false;
                for &id in outgoing.row(source) {
                    let next = graph.links[id].to;
                    if rank[next] != component && wave.send(id)? {
                        self.mark(rank, next);
                    }
                }
            }
        }
        Ok(())
    }
}

/// For V units, E links, Q scenarios and P profiles, preprocessing costs
/// O(Q log(P+1) + P(V+E)). Extra space is O(V+E+Q), independent of P copies.
/// Each wave visits only reached rows, at most 64 times per row, with one
/// O(log(V+1)) heap operation per insertion or removal. Cross links send once.
pub(crate) fn schedule(
    graph: &Graph,
    profiles: &[Profile],
    runner: &mut Runner<'_>,
) -> Result<(), Error> {
    let mut groups = BTreeMap::<Profile, Vec<usize>>::new();
    for (id, &profile) in profiles.iter().enumerate() {
        groups.entry(profile).or_default().push(id);
    }
    let mut frontier = Frontier::new(graph.units);
    for (profile, ids) in groups {
        let outgoing = Rows::new(graph, profile, |link| link.from);
        let rank = ranks(graph, profile, &outgoing);
        for pack in ids.chunks(64) {
            let mut wave = runner.open(pack)?;
            frontier.run(graph, &outgoing, &rank, &mut wave)?;
            wave.finish();
        }
    }
    Ok(())
}
