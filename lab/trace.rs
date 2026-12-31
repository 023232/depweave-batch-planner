//! Compare rebuilds and work at the first three wave boundaries.
//! The independent oracle operates directly on public lock dependencies.
#![forbid(unsafe_code)]

use depweave::{evaluate, host, target, Dependency, Kind, Lock, Profile, Scenario};

const N: usize = 48;

// Include a pair of mutually dependent packages, dev-only edges, a host to
// target transition and a second, unrelated component with no changes.
fn workload() -> Lock {
    let mut dependencies = Vec::new();
    let mut add = |owner, used, kind, platforms| {
        dependencies.push(Dependency {
            owner,
            used,
            kind,
            platforms,
        })
    };
    for n in (1..N).rev() {
        if n == 36 {
            continue;
        }
        add(n, n - 1, Kind::Normal, 0b11);
        if n > 2 && n < 36 && n % 3 == 0 {
            add(n, n - 3, Kind::Dev, 0b01);
        }
    }
    add(16, 17, Kind::Normal, 0b01);
    add(8, 3, Kind::Build, 0b01);
    add(22, 1, Kind::Dev, 0b10);
    Lock {
        packages: N,
        dependencies,
    }
}

fn scenario(i: usize) -> Scenario {
    Scenario {
        profile: Profile {
            target: 0,
            host: 1,
            dev: true,
        },
        changed: vec![if i % 4 == 1 { host(0) } else { target(i % 6) }],
        barriers: vec![target(4 + (i * 5) % 30), host(2 + (i * 7) % 17)],
        roots: vec![35, 17, 34, 0, 47, 9, 35, 8],
    }
}

// A plain queue over individually expanded edges, independent of plan.rs
// and of the executor's bit-packed representation. Count outgoing edges
// even when a destination is pinned or was visited through a parallel edge.
fn oracle(lock: &Lock, s: &Scenario) -> (Vec<usize>, usize, usize) {
    let p = s.profile;
    let mut adjacency = vec![Vec::new(); 2 * lock.packages];
    for dep in &lock.dependencies {
        let (u, v) = (dep.used, dep.owner);
        if dep.platforms & (1 << p.host) != 0 && dep.kind != Kind::Dev {
            adjacency[host(u)].push(host(v));
        }
        if dep.platforms & (1 << p.target) != 0 && (dep.kind != Kind::Dev || p.dev) {
            let source = if dep.kind == Kind::Build {
                host(u)
            } else {
                target(u)
            };
            adjacency[source].push(target(v));
        }
    }
    let mut seen = vec![false; adjacency.len()];
    let mut queue: std::collections::VecDeque<_> = s.changed.iter().copied().collect();
    let mut work = 0;
    while let Some(u) = queue.pop_front() {
        if seen[u] || s.barriers.contains(&u) {
            continue;
        }
        seen[u] = true;
        work += adjacency[u].len();
        queue.extend(adjacency[u].iter().copied());
    }
    let roots = s
        .roots
        .iter()
        .copied()
        .filter(|&v| seen[target(v)])
        .collect();
    (roots, work, adjacency.iter().map(Vec::len).sum())
}

fn main() {
    let lock = workload();
    let batch: Vec<_> = (0..=192).map(scenario).collect();
    let answers: Vec<_> = batch.iter().map(|s| oracle(&lock, s)).collect();
    let edges = answers[0].2;
    for n in [1usize, 2, 16, 32, 63, 64, 65, 96, 127, 128, 129, 192, 193] {
        let run = evaluate(&lock, &batch[..n]).unwrap();
        assert!(run.affected.iter().eq(answers[..n].iter().map(|a| &a.0)));
        let occurrences: usize = run.affected.iter().map(Vec::len).sum();
        let waves = n.div_ceil(64);
        let f = waves * edges;
        let r: usize = answers[..n].iter().map(|a| a.1).sum();
        let ceiling = 2 * f.min(r);
        println!(
            "batch|{n}|{occurrences}|{}|{}|{}|{f}|{r}|{ceiling}",
            run.work.waves,
            2 * waves,
            run.work.sends
        );
    }
    // Work must be zero if no active edge has a reachable source.
    let mut no_change = scenario(0);
    no_change.changed.clear();
    let silent = evaluate(&lock, &[no_change]).unwrap();
    assert!(silent.affected[0].is_empty());
    println!("empty|{}", silent.work.sends);
}
