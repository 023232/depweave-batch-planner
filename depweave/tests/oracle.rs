//! An independent, scalar oracle. It reads lock dependencies directly, creates
//! outgoing rows by evaluating each owner's side, and marks one scenario at a time.

use depweave::{Kind, Lock, Scenario};
use std::collections::BTreeMap;

pub struct Truth {
    pub rows: Vec<Vec<usize>>,
    pub wave_limit: usize,
    pub send_limit: u64,
}

pub fn solve(lock: &Lock, batch: &[Scenario]) -> Truth {
    let mut groups = BTreeMap::new();
    for (i, query) in batch.iter().enumerate() {
        groups.entry(query.profile).or_insert_with(Vec::new).push(i);
    }
    let mut rows = vec![Vec::new(); batch.len()];
    let mut packs = 0;
    let mut full = 0u64;
    let mut live = 0u64;
    let mut blocked = vec![usize::MAX; lock.packages * 2];
    let mut seen = vec![usize::MAX; lock.packages * 2];
    let mut todo = Vec::new();
    for (p, ids) in groups {
        let mut outgoing = vec![Vec::new(); lock.packages * 2];
        let mut edges = 0u64;
        for dep in &lock.dependencies {
            for (side, platform) in [p.target, p.host].iter().enumerate() {
                if (dep.platforms >> platform) & 1 == 0 {
                    continue;
                }
                if dep.kind == Kind::Dev && (side != 0 || !p.dev) {
                    continue;
                }
                let supplier_side = if dep.kind == Kind::Build { 1 } else { side };
                outgoing[dep.used * 2 + supplier_side].push(dep.owner * 2 + side);
                edges += 1;
            }
        }
        let count = ids.len().div_ceil(64);
        packs += count;
        full += count as u64 * edges;
        for id in ids {
            let query = &batch[id];
            for &u in &query.barriers {
                blocked[u] = id;
            }
            todo.extend_from_slice(&query.changed);
            while let Some(u) = todo.pop() {
                if blocked[u] == id || seen[u] == id {
                    continue;
                }
                seen[u] = id;
                live += outgoing[u].len() as u64;
                todo.extend_from_slice(&outgoing[u]);
            }
            for &root in &query.roots {
                if seen[root * 2] == id {
                    rows[id].push(root);
                }
            }
        }
    }
    Truth {
        rows,
        wave_limit: 2 * packs,
        send_limit: 2 * live.min(full),
    }
}
