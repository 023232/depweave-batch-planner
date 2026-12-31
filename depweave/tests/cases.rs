//! Functional fixtures. Scenario IDs and case indices are stable across hosts.

use crate::Check;
use depweave::{Dependency, Kind, Lock, Profile, Scenario};

pub fn dep(owner: usize, used: usize, kind: Kind, platforms: u32) -> Dependency {
    Dependency {
        owner,
        used,
        kind,
        platforms,
    }
}

pub fn profile(target: u8, host: u8, dev: bool) -> Profile {
    Profile { target, host, dev }
}

pub fn query(p: Profile, changed: Vec<usize>, barriers: Vec<usize>, roots: Vec<usize>) -> Scenario {
    Scenario {
        profile: p,
        changed,
        barriers,
        roots,
    }
}

fn subset(mask: usize, n: usize) -> Vec<usize> {
    (0..n).filter(|&i| mask & (1 << i) != 0).collect()
}

pub fn roles(check: &mut Check) {
    let mut batch = Vec::new();
    for p in [
        profile(0, 1, false),
        profile(0, 1, true),
        profile(1, 0, true),
        profile(31, 31, true),
        profile(0, 31, false),
    ] {
        for seeds in 0..4 {
            for pins in 0..16 {
                batch.push(query(
                    p,
                    subset(seeds, 2),
                    subset(pins, 4),
                    vec![2, 0, 1, 3, 2],
                ));
            }
        }
    }
    for kind in [Kind::Dev, Kind::Normal, Kind::Build] {
        for mask in [0, 1, 2, 3, 1 << 31, u32::MAX] {
            let lock = Lock {
                packages: 4,
                dependencies: vec![
                    dep(3, 2, Kind::Dev, u32::MAX),
                    dep(1, 0, kind, mask),
                    dep(2, 1, Kind::Build, u32::MAX),
                ],
            };
            check.valid(&lock, &batch);
        }
    }
}

pub fn cycles(check: &mut Check) {
    // Enumerate every directed target graph on three vertices, all source sets,
    // and all barrier sets, including self-loops and source/barrier collisions.
    let mut batch = Vec::new();
    for sources in 0..8 {
        for pins in 0..8 {
            let units = |m| subset(m, 3).into_iter().map(|x| 2 * x).collect();
            batch.push(query(
                profile(0, 0, true),
                units(sources),
                units(pins),
                vec![1, 0, 2, 1],
            ));
        }
    }
    for mask in 0..512 {
        let mut dependencies = Vec::new();
        for i in subset(mask, 9) {
            dependencies.push(dep(i / 3, i % 3, Kind::Dev, 1));
            if i % 4 == 1 {
                dependencies.push(dep(i / 3, i % 3, Kind::Normal, 1));
            }
        }
        check.valid(
            &Lock {
                packages: 3,
                dependencies,
            },
            &batch,
        );
    }
}

pub fn boundaries(check: &mut Check) {
    let tiny = Lock {
        packages: 1,
        dependencies: vec![],
    };
    let zero = Lock {
        packages: 0,
        dependencies: vec![],
    };
    let q = query(profile(31, 31, true), vec![], vec![], vec![]);
    check.valid(&zero, &[]);
    check.valid(&zero, std::slice::from_ref(&q));
    for n in [200_001, usize::MAX] {
        check.invalid(
            &Lock {
                packages: n,
                dependencies: vec![],
            },
            &[],
        );
    }
    for (owner, used) in [(0, 1), (1, 0), (usize::MAX, 0)] {
        check.invalid(
            &Lock {
                packages: 1,
                dependencies: vec![dep(owner, used, Kind::Dev, 0)],
            },
            &[],
        );
    }
    for field in 0..5 {
        let mut bad = q.clone();
        match field {
            0 => bad.profile.target = 32,
            1 => bad.profile.host = 255,
            2 => bad.changed.push(2),
            3 => bad.barriers.push(usize::MAX),
            _ => bad.roots.push(1),
        }
        check.invalid(&tiny, &[q.clone(), bad]);
    }
    let mut batch = vec![q.clone(); 8192];
    check.valid(&tiny, &batch);
    batch.push(q.clone());
    check.invalid(&tiny, &batch);

    let mut repeated = query(q.profile, vec![0], vec![], vec![0; 999_999]);
    check.valid(&tiny, std::slice::from_ref(&repeated));
    repeated.barriers.push(0);
    check.invalid(&tiny, &[repeated]);

    let mut dense = Lock {
        packages: 1,
        dependencies: vec![dep(0, 0, Kind::Normal, 0); 600_000],
    };
    check.valid(&dense, std::slice::from_ref(&q));
    dense.dependencies.push(dep(0, 0, Kind::Normal, 1));
    check.invalid(&dense, &[]);

    let n = 200_000;
    let mut dependencies: Vec<_> = (1..n).map(|i| dep(i, i - 1, Kind::Normal, 1)).collect();
    dependencies.push(dep(0, n - 1, Kind::Normal, 1));
    let lock = Lock {
        packages: n,
        dependencies,
    };
    let p = profile(0, 0, false);
    check.valid(
        &lock,
        &[
            query(p, vec![0], vec![], vec![n - 1, 12, n / 2]),
            query(p, vec![0], vec![2 * (n / 2)], vec![n - 1, n / 2, n / 2 - 1]),
        ],
    );
}

pub fn lanes(check: &mut Check) {
    let n = 64;
    let mut dependencies = Vec::new();
    for i in 0..n {
        dependencies.push(dep((i + 1) % n, i, Kind::Normal, 0x8000_0001));
        dependencies.push(dep((i + 5) % n, i, Kind::Build, 0x8000_0002));
        dependencies.push(dep((i + 7) % n, i, Kind::Dev, 3));
    }
    let lock = Lock {
        packages: n,
        dependencies,
    };
    for size in [
        0, 1, 2, 31, 32, 33, 62, 63, 64, 65, 127, 128, 129, 191, 192, 193, 255, 256, 257, 511,
    ] {
        let mut batch = Vec::new();
        for i in 0..size {
            let p = if size < 130 {
                profile(0, 31, true)
            } else {
                [
                    profile(1, 0, false),
                    profile(31, 1, true),
                    profile(0, 31, false),
                ][i % 3]
            };
            let source = (i * 29 + 7) % (2 * n);
            let seeds = if i % 13 == 4 {
                vec![]
            } else {
                vec![source, source]
            };
            let block = if i % 11 == 2 {
                source
            } else {
                2 * ((i + 6) % n)
            };
            let mut roots: Vec<usize> = (0..n).rev().step_by(3).collect();
            roots.extend([i % n, (i + 4) % n, i % n]);
            batch.push(query(p, seeds, vec![block, block], roots));
        }
        check.valid(&lock, &batch);
    }
}

struct Sequence(u64);

impl Sequence {
    fn next_word(&mut self) -> u32 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 32) as u32
    }

    fn index(&mut self, upper: usize) -> usize {
        self.next_word() as usize % upper
    }

    fn list(&mut self, upper: usize, length: usize) -> Vec<usize> {
        let n = self.index(length + 1);
        (0..n).map(|_| self.index(upper)).collect()
    }
}

pub fn differential(check: &mut Check) {
    let mut rng = Sequence(0x7140_38d5_3af1_6b02);
    for _ in 0..256 {
        let n = 1 + rng.index(45);
        let mut dependencies = Vec::new();
        for _ in 0..rng.index(4 * n + 1) {
            let kind = [Kind::Normal, Kind::Build, Kind::Dev][rng.index(3)];
            let mask = [0, 1, 2, 3, 1 << 31, u32::MAX, rng.next_word()][rng.index(7)];
            dependencies.push(dep(rng.index(n), rng.index(n), kind, mask));
        }
        let mut batch = Vec::new();
        let platforms = [0, 1, 31, rng.index(32) as u8];
        for _ in 0..1 + rng.index(90) {
            let p = profile(
                platforms[rng.index(4)],
                platforms[rng.index(4)],
                rng.index(2) == 0,
            );
            batch.push(query(
                p,
                rng.list(n * 2, 8),
                rng.list(n * 2, 9),
                rng.list(n, 2 * n),
            ));
        }
        check.valid(
            &Lock {
                packages: n,
                dependencies,
            },
            &batch,
        );
    }
}
