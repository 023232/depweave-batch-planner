//! Workload builders for the release evaluator. All edges stay within an ordered
//! package pair or move to a later pair. Host-to-target edges never go back.

use crate::cases::{dep, profile, query};
use depweave::{Kind, Lock, Scenario};

pub type Workload = (Lock, Vec<Scenario>);

pub fn probe() -> Workload {
    let w = 16;
    let n = w * 48;
    let mut dependencies = Vec::new();
    for owner in (w..n).rev() {
        for (jump, mask) in [(0, 15), (1, 5), (3, 10)] {
            let used = (owner / w - 1) * w + (owner + jump) % w;
            dependencies.push(dep(owner, used, Kind::Normal, mask));
        }
    }
    let mut batch = Vec::new();
    for i in 0..384 {
        let p = profile((i % 4) as u8, 0, false);
        let pin = w * (1 + i % 47) + i % w;
        batch.push(query(
            p,
            vec![2 * (i / 4 % w)],
            vec![2 * pin],
            (n - w..n).collect(),
        ));
    }
    (
        Lock {
            packages: n,
            dependencies,
        },
        batch,
    )
}

pub fn staggered() -> Workload {
    let n = 960;
    let mut dependencies = Vec::new();
    for i in (1..n).rev() {
        dependencies.push(dep(i, i - 1, Kind::Dev, 1));
        if i >= 7 && i % 5 == 4 {
            dependencies.push(dep(i, i - 7, Kind::Dev, 1));
        }
    }
    let mut batch = Vec::new();
    for i in 0..256 {
        let start = ((i * 41 + 17) % 64) * 13;
        let pins = if i % 4 == 2 {
            vec![2 * (start + 61)]
        } else {
            vec![]
        };
        batch.push(query(
            profile(0, 7, true),
            vec![2 * start],
            pins,
            (0..n).step_by(17).collect(),
        ));
    }
    (
        Lock {
            packages: n,
            dependencies,
        },
        batch,
    )
}

pub fn islands() -> Workload {
    let width = 24;
    let n = width * 512;
    let mut dependencies = Vec::new();
    for i in (0..n).rev() {
        if i % width != 0 {
            dependencies.push(dep(i, i - 1, Kind::Normal, u32::MAX));
        }
        if i % width == 9 {
            dependencies.push(dep(i, i - 4, Kind::Build, u32::MAX));
        }
    }
    let mut batch = Vec::new();
    for i in 0..260 {
        let base = width * ((i * 113 + 3) % 512);
        let p = profile((i % 4) as u8, 31, false);
        let seed = 2 * (base + i % 4) + (i % 2);
        let pins = if i % 3 == 0 {
            vec![2 * (base + 12)]
        } else {
            vec![]
        };
        let roots = vec![base + 23, 0, base + 10, n - 1, base + 23];
        batch.push(query(p, vec![seed], pins, roots));
    }
    (
        Lock {
            packages: n,
            dependencies,
        },
        batch,
    )
}

pub fn switchboard() -> Workload {
    let platforms = [0, 3, 7, 11, 14, 20, 27, 31];
    let w = 16;
    let n = 32 * w;
    let mut dependencies = Vec::new();
    for owner in (w..n).rev() {
        let base = (owner / w - 1) * w;
        for (j, &platform) in platforms.iter().enumerate() {
            let bit = 1 << platform;
            dependencies.push(dep(owner, base + owner % w, Kind::Normal, bit));
            dependencies.push(dep(owner, base + (owner + 1 + j) % w, Kind::Normal, bit));
            dependencies.push(dep(owner, base + (owner + 3) % w, Kind::Build, bit));
            if owner % 3 == 2 {
                dependencies.push(dep(owner, base + (owner + 5) % w, Kind::Dev, bit));
            }
        }
    }
    let mut batch = Vec::new();
    for i in 0..512 {
        let j = i % platforms.len();
        let p = profile(platforms[j], platforms[(j + 3) % 8], j & 1 == 1);
        let changes = vec![2 * ((i / 8) % w) + 1, 2 * ((i * 3) % w)];
        let pins = vec![2 * (w + i % (n - w)), 2 * (i % n) + 1];
        batch.push(query(p, changes, pins, (n - w..n).rev().collect()));
    }
    (
        Lock {
            packages: n,
            dependencies,
        },
        batch,
    )
}

pub fn paired() -> Workload {
    let n = 512;
    let mut dependencies = Vec::new();
    for head in (0..n).step_by(2).rev() {
        dependencies.push(dep(head, head + 1, Kind::Normal, 3));
        dependencies.push(dep(head + 1, head, Kind::Normal, 3));
        dependencies.push(dep(head + 1, head, Kind::Dev, 3));
        if head > 0 {
            dependencies.push(dep(head, head - 1, Kind::Normal, 3));
            dependencies.push(dep(head + 1, head - 2, Kind::Build, 3));
        }
    }
    let mut batch = Vec::new();
    for i in 0..384 {
        let p = profile((i % 2) as u8, 0, i % 2 == 0);
        let start = (i * 23 + 5) % 200;
        let changes = vec![2 * start + 1, 2 * (start + 13)];
        let pins = vec![2 * (start + 8), 2 * (start + 95) + 1];
        batch.push(query(p, changes, pins, (0..n).rev().step_by(7).collect()));
    }
    (
        Lock {
            packages: n,
            dependencies,
        },
        batch,
    )
}

/// Preserve all answers up to a bijection while removing any correlation
/// between numeric package IDs and the construction order of the dependency DAG.
pub fn relabel((mut lock, mut batch): Workload) -> Workload {
    let mut map: Vec<_> = (0..lock.packages).collect();
    let mut state = 91_733u64 + lock.dependencies.len() as u64;
    for i in (1..map.len()).rev() {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        map.swap(i, ((state >> 16) % (i + 1) as u64) as usize);
    }
    for edge in &mut lock.dependencies {
        edge.owner = map[edge.owner];
        edge.used = map[edge.used];
    }
    for item in &mut batch {
        for unit in item.changed.iter_mut().chain(&mut item.barriers) {
            *unit = 2 * map[*unit / 2] + *unit % 2;
        }
        for root in &mut item.roots {
            *root = map[*root];
        }
    }
    (lock, batch)
}
