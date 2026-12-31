//! Public release probe. The lockfile is a DAG; the independent check runs
//! in prerequisite order and uses only target units and normal dependencies.

use depweave::{evaluate, target, Dependency, Kind, Lock, Profile, Scenario};
use std::hint::black_box;
use std::time::Instant;

const WIDTH: usize = 16;
const LAYERS: usize = 48;
const COUNT: usize = 384;

fn workload() -> (Lock, Vec<Scenario>) {
    let n = WIDTH * LAYERS;
    let mut dependencies = Vec::new();
    for owner in (WIDTH..n).rev() {
        let base = owner / WIDTH * WIDTH - WIDTH;
        for (stride, platforms) in [(0, 15), (1, 5), (3, 10)] {
            dependencies.push(Dependency {
                owner,
                used: base + (owner + stride) % WIDTH,
                kind: Kind::Normal,
                platforms,
            });
        }
    }
    let mut batch = Vec::new();
    for i in 0..COUNT {
        batch.push(Scenario {
            profile: Profile {
                target: (i % 4) as u8,
                host: 0,
                dev: false,
            },
            changed: vec![target((i / 4) % WIDTH)],
            barriers: vec![target(WIDTH * (1 + i % (LAYERS - 1)) + i % WIDTH)],
            roots: (n - WIDTH..n).collect(),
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

fn check(lock: &Lock, batch: &[Scenario]) -> Vec<Vec<usize>> {
    let mut result = Vec::new();
    for s in batch {
        let mut dirty = vec![false; lock.packages];
        dirty[s.changed[0] / 2] = true;
        for d in lock.dependencies.iter().rev() {
            if d.platforms & (1 << s.profile.target) != 0 && !s.barriers.contains(&target(d.owner))
            {
                dirty[d.owner] |= dirty[d.used];
            }
        }
        result.push(s.roots.iter().copied().filter(|&i| dirty[i]).collect());
    }
    result
}

fn main() {
    let (lock, batch) = workload();
    let expected = check(&lock, &batch);
    let warm = evaluate(&lock, &batch).expect("warm-up failed");
    assert_eq!(warm.affected, expected);
    let mut samples = Vec::new();
    for _ in 0..5 {
        let start = Instant::now();
        let run = black_box(evaluate(black_box(&lock), black_box(&batch))).expect("probe failed");
        samples.push(start.elapsed());
        assert_eq!(run, warm);
    }
    samples.sort();
    // 4 profiles x 2 packs x 2 sides x 2 active edges per owner.
    let bound = 2 * 4 * 2 * 2 * 2 * WIDTH * (LAYERS - 1);
    println!(
        "verified={} waves={} sends={} budget={} median_us={}",
        batch.len(),
        warm.work.waves,
        warm.work.sends,
        bound,
        samples[2].as_micros()
    );
}
