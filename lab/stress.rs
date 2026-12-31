//! A reproducible, independent fixed-point oracle for mixed host / target
//! profiles. Check the complete output vectors, including duplicates.
#![forbid(unsafe_code)]

use depweave::{evaluate, host, target, Dependency, Kind, Lock, Profile, Scenario};

struct Sequence(u64);
impl Sequence {
    fn pick(&mut self, bound: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 32) as usize % bound
    }
}

fn expected(lock: &Lock, s: &Scenario) -> Vec<usize> {
    let mut dirty = vec![false; lock.packages * 2];
    let mut fixed = dirty.clone();
    for &u in &s.barriers {
        fixed[u] = true;
    }
    for &id in &s.changed {
        dirty[id] = !fixed[id];
    }
    let p = s.profile;
    loop {
        let old = dirty.clone();
        for edge in &lock.dependencies {
            let (u, v) = (edge.used, edge.owner);
            if edge.platforms & (1u32 << p.host) != 0 && edge.kind != Kind::Dev && !fixed[host(v)] {
                dirty[host(v)] |= old[host(u)];
            }
            if edge.platforms & (1u32 << p.target) != 0 && !fixed[target(v)] {
                dirty[target(v)] |= match edge.kind {
                    Kind::Normal => old[target(u)],
                    Kind::Build => old[host(u)],
                    Kind::Dev => p.dev && old[target(u)],
                };
            }
        }
        if dirty == old {
            break;
        }
    }
    s.roots
        .iter()
        .copied()
        .filter(|&n| dirty[target(n)])
        .collect()
}

fn generate(n: usize, q: usize, gen: &mut Sequence) -> (Lock, Vec<Scenario>) {
    let dependencies = (0..n * 3)
        .map(|i| Dependency {
            used: gen.pick(n),
            owner: gen.pick(n),
            kind: [Kind::Build, Kind::Normal, Kind::Dev][gen.pick(3)],
            platforms: match i % 7 {
                0 => 0,
                1 => u32::MAX,
                2 => 1 << 31,
                _ => gen.pick(usize::MAX) as u32,
            },
        })
        .collect();
    let mut batch = Vec::with_capacity(q);
    for id in 0..q {
        let profile = Profile {
            target: (id % 32) as u8,
            host: (id / 32 % 32) as u8,
            dev: (id / 1024) % 2 != 0,
        };
        let mut changed: Vec<_> = (0..gen.pick(8)).map(|_| gen.pick(n * 2)).collect();
        let mut barriers: Vec<_> = (0..gen.pick(5)).map(|_| gen.pick(n * 2)).collect();
        if id % 7 == 0 {
            changed.push(0);
            barriers.push(0);
        }
        let mut roots = vec![0, n - 1, 0];
        roots.extend((0..gen.pick(12)).map(|_| gen.pick(n)));
        batch.push(Scenario {
            profile,
            changed,
            barriers,
            roots,
        });
    }
    (
        Lock {
            packages: n,
            dependencies,
        },
        batch,
    )
}

fn main() {
    let mut sequence = Sequence(20_261_231);
    let mut scenarios = 0;
    let mut roots = 0;
    for k in 0..=64 {
        let n = if k == 0 { 7 } else { 1 + sequence.pick(35) };
        let q = if k == 0 { 8192 } else { 129 };
        let (lock, batch) = generate(n, q, &mut sequence);
        let wanted: Vec<_> = batch.iter().map(|s| expected(&lock, s)).collect();
        let run = evaluate(&lock, &batch).unwrap();
        assert_eq!(run.affected, wanted);
        assert_eq!(evaluate(&lock, &batch).unwrap(), run);
        scenarios += batch.len();
        roots += batch.iter().map(|s| s.roots.len()).sum::<usize>();
    }
    println!("locks=65 profiles=2048 scenarios={scenarios} root_positions={roots} repeats=2");
}
