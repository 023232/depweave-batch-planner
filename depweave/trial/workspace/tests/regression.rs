use depweave::Kind::{Build, Dev, Normal};
use depweave::{evaluate, host, target, Dependency, Error, Kind, Lock, Profile, Scenario};

fn lock(packages: usize, rows: &[(usize, usize, Kind, u32)]) -> Lock {
    Lock {
        packages,
        dependencies: rows
            .iter()
            .map(|&(owner, used, kind, platforms)| Dependency {
                owner,
                used,
                kind,
                platforms,
            })
            .collect(),
    }
}

fn profile(target: u8, host: u8, dev: bool) -> Profile {
    Profile { target, host, dev }
}

fn case(p: Profile, changed: &[usize], barriers: &[usize], roots: &[usize]) -> Scenario {
    Scenario {
        profile: p,
        changed: changed.to_vec(),
        barriers: barriers.to_vec(),
        roots: roots.to_vec(),
    }
}

fn releases(lock: &Lock, batch: &[Scenario]) -> Result<Vec<Vec<usize>>, Error> {
    evaluate(lock, batch).map(|run| run.affected)
}

#[test]
fn normal_propagates_to_consumers_only() {
    let graph = lock(
        4,
        &[(3, 2, Normal, 1), (2, 1, Normal, 1), (1, 0, Normal, 1)],
    );
    let p = profile(0, 0, false);
    let roots = [0, 1, 2, 3];
    let batch = [
        case(p, &[target(1)], &[], &roots),
        case(p, &[target(3)], &[], &roots),
        case(p, &[host(0)], &[], &roots),
    ];
    assert_eq!(
        releases(&graph, &batch),
        Ok(vec![vec![1, 2, 3], vec![3], vec![]])
    );
}

#[test]
fn build_fans_out_from_host_only() {
    let graph = lock(4, &[(1, 0, Build, 1), (2, 1, Normal, 1), (3, 1, Build, 1)]);
    let p = profile(0, 0, false);
    let roots = [0, 1, 2, 3];
    let batch = [
        case(p, &[host(0)], &[], &roots),
        case(p, &[target(0)], &[], &roots),
        case(p, &[host(0)], &[host(1)], &roots),
        case(p, &[host(0)], &[target(1)], &roots),
    ];
    assert_eq!(
        releases(&graph, &batch),
        Ok(vec![vec![1, 2, 3], vec![0], vec![1, 2], vec![3]])
    );
}

#[test]
fn build_checks_each_destination_platform() {
    let graph = lock(
        6,
        &[
            (1, 0, Normal, 2),
            (2, 1, Build, 2),
            (3, 2, Build, 1),
            (4, 3, Build, 1),
            (5, 3, Normal, 1),
        ],
    );
    let p = profile(0, 1, false);
    let roots = [0, 1, 2, 3, 4, 5];
    let batch = [
        case(p, &[host(0)], &[], &roots),
        case(p, &[host(0)], &[host(2)], &roots),
        case(p, &[target(0)], &[], &roots),
        case(profile(1, 0, false), &[host(0)], &[], &roots),
    ];
    assert_eq!(
        releases(&graph, &batch),
        Ok(vec![vec![3, 5], vec![], vec![0], vec![]])
    );
}

#[test]
fn dev_is_target_only_and_still_needs_a_platform_match() {
    let graph = lock(4, &[(1, 0, Dev, 1), (2, 1, Normal, 1), (3, 1, Build, 1)]);
    let roots = [0, 1, 2, 3];
    let on = profile(0, 0, true);
    let batch = [
        case(profile(0, 0, false), &[target(0)], &[], &roots),
        case(on, &[target(0)], &[], &roots),
        case(on, &[host(0)], &[], &roots),
        case(profile(1, 0, true), &[target(0)], &[], &roots),
    ];
    assert_eq!(
        releases(&graph, &batch),
        Ok(vec![vec![0], vec![0, 1, 2], vec![], vec![0]])
    );
}

#[test]
fn zero_and_top_bits_apply_to_hosts_and_targets() {
    let high = 1 << 31;
    let graph = lock(
        6,
        &[
            (1, 0, Normal, high),
            (2, 0, Normal, 1),
            (3, 0, Build, 0),
            (4, 1, Build, 1),
            (5, 2, Build, high),
        ],
    );
    let roots = [1, 2, 3, 4, 5];
    let seeds = [target(0), host(0)];
    let batch = [
        case(profile(31, 0, true), &seeds, &[], &roots),
        case(profile(0, 31, true), &seeds, &[], &roots),
        case(profile(30, 30, true), &seeds, &[], &roots),
    ];
    assert_eq!(
        releases(&graph, &batch),
        Ok(vec![vec![1, 5], vec![2, 4], vec![]])
    );
}

#[test]
fn self_dependencies_and_parallel_links_obey_their_own_conditions() {
    let graph = lock(
        3,
        &[
            (0, 0, Build, 1),
            (0, 0, Normal, 1),
            (1, 0, Normal, 2),
            (1, 0, Normal, 1),
            (1, 0, Normal, 1),
            (2, 1, Dev, 1),
            (2, 1, Normal, 0),
        ],
    );
    let roots = [2, 1, 0, 1];
    let batch = [
        case(profile(0, 0, true), &[host(0)], &[], &roots),
        case(profile(0, 0, false), &[host(0)], &[], &roots),
        case(profile(1, 0, true), &[target(0)], &[], &roots),
    ];
    assert_eq!(
        releases(&graph, &batch),
        Ok(vec![vec![2, 1, 0, 1], vec![1, 0, 1], vec![1, 0, 1]])
    );
}

#[test]
fn barriers_win_over_duplicates_and_later_arrivals() {
    let graph = lock(3, &[(1, 0, Normal, 1), (2, 1, Normal, 1)]);
    let p = profile(0, 0, false);
    let roots = [0, 1, 2];
    let seeds = [target(0), target(1), target(1)];
    let batch = [
        case(p, &seeds, &[target(1), target(1)], &roots),
        case(p, &seeds, &[target(0)], &roots),
        case(p, &seeds, &seeds, &roots),
        case(p, &seeds, &[], &roots),
    ];
    assert_eq!(
        releases(&graph, &batch),
        Ok(vec![vec![0], vec![1, 2], vec![], vec![0, 1, 2]])
    );
}

#[test]
fn blocking_one_path_preserves_the_other() {
    let graph = lock(
        5,
        &[
            (4, 3, Normal, 1),
            (3, 1, Normal, 1),
            (3, 2, Normal, 1),
            (1, 0, Normal, 1),
            (2, 0, Normal, 1),
        ],
    );
    let p = profile(0, 0, false);
    let roots = [1, 2, 3, 4];
    let batch = [
        case(p, &[target(0)], &[target(1)], &roots),
        case(p, &[target(0)], &[target(2)], &roots),
        case(p, &[target(0)], &[target(1), target(2)], &roots),
        case(p, &[target(0)], &[target(3)], &roots),
    ];
    assert_eq!(
        releases(&graph, &batch),
        Ok(vec![vec![2, 3, 4], vec![1, 3, 4], vec![], vec![1, 2]])
    );
}

#[test]
fn roots_select_targets_in_caller_order_with_multiplicity() {
    let graph = lock(6, &[]);
    let p = profile(3, 3, false);
    let roots = [5, 0, 3, 3, 1, 4, 5, 0, 2];
    let changed = [target(0), host(1), target(3), host(4), target(5), target(3)];
    let batch = [
        case(p, &changed, &[], &roots),
        case(p, &changed, &[], &[]),
        case(p, &[], &[], &roots),
    ];
    assert_eq!(
        releases(&graph, &batch),
        Ok(vec![vec![5, 0, 3, 3, 5, 0], vec![], vec![]])
    );
}

#[test]
fn opposite_entry_points_in_a_two_cycle_feed_both_exits() {
    let graph = lock(
        6,
        &[
            (4, 2, Normal, 1),
            (5, 3, Normal, 1),
            (3, 2, Normal, 1),
            (2, 3, Normal, 1),
            (3, 1, Normal, 1),
            (2, 0, Normal, 1),
        ],
    );
    let p = profile(0, 0, false);
    let roots = [2, 3, 4, 5];
    let batch = [
        case(p, &[target(0)], &[], &roots),
        case(p, &[target(1)], &[], &roots),
        case(p, &[target(3)], &[target(2)], &roots),
        case(p, &[target(2)], &[target(3)], &roots),
    ];
    assert_eq!(
        releases(&graph, &batch),
        Ok(vec![
            vec![2, 3, 4, 5],
            vec![2, 3, 4, 5],
            vec![3, 5],
            vec![2, 4]
        ])
    );
}

#[test]
fn late_arrivals_reach_a_previously_visited_exit() {
    let graph = lock(
        4,
        &[
            (3, 2, Normal, 1),
            (2, 1, Normal, 1),
            (1, 2, Normal, 1),
            (1, 0, Normal, 1),
        ],
    );
    let p = profile(0, 0, false);
    let first = case(p, &[target(0)], &[], &[3, 2, 1, 0]);
    let second = case(p, &[target(2)], &[target(1)], &[3, 2, 1, 0]);
    let mut batch = [first, second];
    assert_eq!(
        releases(&graph, &batch),
        Ok(vec![vec![3, 2, 1, 0], vec![3, 2]])
    );
    batch.reverse();
    assert_eq!(
        releases(&graph, &batch),
        Ok(vec![vec![3, 2], vec![3, 2, 1, 0]])
    );
}

#[test]
fn overlapping_cycles_close_even_with_per_lane_cuts() {
    let graph = lock(
        6,
        &[
            (5, 4, Normal, 1),
            (4, 3, Normal, 1),
            (3, 2, Normal, 1),
            (2, 4, Normal, 1),
            (2, 1, Dev, 1),
            (1, 0, Normal, 1),
            (0, 2, Normal, 1),
        ],
    );
    let roots = [0, 1, 2, 3, 4, 5];
    let on = profile(0, 0, true);
    let batch = [
        case(on, &[target(4)], &[], &roots),
        case(profile(0, 0, false), &[target(0)], &[], &roots),
        case(on, &[target(0)], &[target(3)], &roots),
        case(on, &[target(1)], &[], &roots),
        case(on, &[target(3)], &[target(2)], &roots),
    ];
    assert_eq!(
        releases(&graph, &batch),
        Ok(vec![
            roots.to_vec(),
            vec![0, 1],
            vec![0, 1, 2],
            roots.to_vec(),
            vec![3, 4, 5]
        ])
    );
}

#[test]
fn isolated_lanes_across_multiple_full_groups_and_a_tail() {
    let graph = lock(4, &[(1, 0, Normal, 1), (2, 1, Normal, 1), (3, 0, Build, 1)]);
    let p = profile(0, 0, false);
    let roots = [3, 2, 1, 0];
    let mut batch = Vec::new();
    let mut expected = Vec::new();
    for i in 0..129 {
        let (changed, barriers, answer) = match i {
            0 | 127 => (vec![target(0)], vec![target(1)], vec![0]),
            1 | 63 | 128 => (vec![target(0)], vec![], vec![2, 1, 0]),
            31 | 64 => (vec![host(0)], vec![], vec![3]),
            32 | 65 => (vec![target(2)], vec![target(2)], vec![]),
            _ => (vec![], vec![], vec![]),
        };
        batch.push(case(p, &changed, &barriers, &roots));
        expected.push(answer);
    }
    assert_eq!(releases(&graph, &batch), Ok(expected));
}

#[test]
fn empty_graph_empty_batch_and_repeated_calls() {
    let empty = lock(0, &[]);
    let p = profile(31, 31, true);
    let none = case(p, &[], &[], &[]);
    assert_eq!(releases(&empty, &[]), Ok(vec![]));
    assert_eq!(
        releases(&empty, &[none.clone(), none]),
        Ok(vec![vec![], vec![]])
    );
    let graph = lock(1, &[]);
    let active = case(p, &[target(0)], &[], &[0]);
    let pinned = case(p, &[target(0)], &[target(0)], &[0]);
    assert_eq!(
        releases(&graph, &[active.clone(), pinned.clone()]),
        Ok(vec![vec![0], vec![]])
    );
    assert_eq!(
        releases(&graph, &[pinned, active]),
        Ok(vec![vec![], vec![0]])
    );
}

#[test]
fn last_legal_package_and_unit_are_distinct() {
    let last = 199_999;
    let graph = lock(200_000, &[(0, last, Build, 1 << 31)]);
    let p = profile(31, 31, true);
    let batch = [
        case(p, &[399_999], &[], &[last, 0]),
        case(p, &[399_998], &[], &[last, 0]),
    ];
    assert_eq!((target(last), host(last)), (399_998, 399_999));
    assert_eq!(releases(&graph, &batch), Ok(vec![vec![0], vec![last]]));
}

#[test]
fn invalid_dependency_or_graph_size_is_rejected_even_without_scenarios() {
    for graph in [
        lock(1, &[(1, 0, Normal, 1)]),
        lock(1, &[(0, 1, Dev, 0)]),
        lock(200_001, &[]),
        lock(usize::MAX, &[]),
    ] {
        assert_eq!(evaluate(&graph, &[]), Err(Error::InvalidInput));
    }
}

#[test]
fn dependency_limit_counts_parallel_entries_before_expansion() {
    let mut graph = lock(2, &[(1, 0, Normal, 1)]);
    let edge = graph.dependencies[0];
    graph.dependencies.resize(600_000, edge);
    let batch = [case(profile(0, 0, false), &[target(0)], &[], &[1])];
    assert_eq!(releases(&graph, &batch), Ok(vec![vec![1]]));
    graph.dependencies.push(edge);
    assert_eq!(evaluate(&graph, &batch), Err(Error::InvalidInput));
}

#[test]
fn invalid_last_scenario_rejects_the_batch() {
    let graph = lock(2, &[]);
    let p = profile(31, 31, false);
    let valid = case(p, &[3], &[2], &[1]);
    for invalid in [
        case(p, &[4], &[], &[]),
        case(p, &[], &[4], &[]),
        case(p, &[], &[], &[2]),
        case(profile(32, 0, true), &[], &[], &[]),
        case(profile(0, 32, false), &[], &[], &[]),
    ] {
        assert_eq!(
            evaluate(&graph, &[valid.clone(), invalid]),
            Err(Error::InvalidInput)
        );
    }
}

#[test]
fn batch_and_entry_limits_are_inclusive() {
    let graph = lock(1, &[]);
    let p = profile(0, 0, false);
    let mut batch = vec![case(p, &[], &[], &[]); 8192];
    batch[8191] = case(p, &[target(0)], &[], &[0]);
    let answers = releases(&graph, &batch).unwrap();
    assert_eq!(answers.len(), 8192);
    assert!(answers[..8191].iter().all(Vec::is_empty));
    assert_eq!(answers[8191], vec![0]);
    batch.push(case(p, &[], &[], &[]));
    assert_eq!(evaluate(&graph, &batch), Err(Error::InvalidInput));

    let mut lists = [
        case(p, &[target(0)], &[host(0)], &[0]),
        case(p, &[], &[], &[]),
    ];
    lists[1].barriers.resize(999_997, target(0));
    assert_eq!(releases(&graph, &lists), Ok(vec![vec![0], vec![]]));
    lists[1].roots.push(0);
    assert_eq!(evaluate(&graph, &lists), Err(Error::InvalidInput));
}

#[test]
fn long_cycle_reaches_earlier_rows_and_respects_a_cut() {
    let n = 16_384;
    let mut graph = lock(n, &[(0, n - 1, Normal, 1)]);
    for owner in 1..n {
        graph.dependencies.push(Dependency {
            owner,
            used: owner - 1,
            kind: Normal,
            platforms: 1,
        });
    }
    let p = profile(0, 0, false);
    let roots = [0, n / 2, n - 1];
    let batch = [
        case(p, &[target(0)], &[], &roots),
        case(p, &[target(n / 2)], &[target(n - 1)], &roots),
        case(p, &[target(n - 1)], &[], &roots),
    ];
    assert_eq!(
        releases(&graph, &batch),
        Ok(vec![roots.to_vec(), vec![n / 2], roots.to_vec()])
    );
}

// Independent scalar check using separate per-package host and target flags.
// Sweep the lockfile itself to a fixed point, without using work counters.
fn expected(graph: &Lock, s: &Scenario) -> Vec<usize> {
    let mut t = vec![false; graph.packages];
    let mut h = vec![false; graph.packages];
    for i in 0..graph.packages {
        t[i] = s.changed.contains(&target(i)) && !s.barriers.contains(&target(i));
        h[i] = s.changed.contains(&host(i)) && !s.barriers.contains(&host(i));
    }
    loop {
        let mut grew = false;
        for dep in &graph.dependencies {
            let a = dep.owner;
            let b = dep.used;
            let affects_target = match dep.kind {
                Normal => t[b],
                Build => h[b],
                Dev => t[b] && s.profile.dev,
            };
            if !t[a]
                && affects_target
                && dep.platforms & (1 << s.profile.target) != 0
                && !s.barriers.contains(&target(a))
            {
                t[a] = true;
                grew = true;
            }
            if !h[a]
                && h[b]
                && dep.kind != Dev
                && dep.platforms & (1 << s.profile.host) != 0
                && !s.barriers.contains(&host(a))
            {
                h[a] = true;
                grew = true;
            }
        }
        if !grew {
            return s.roots.iter().copied().filter(|&i| t[i]).collect();
        }
    }
}

#[test]
fn interleaved_profiles_match_independent_scalar_closures() {
    let high = 1 << 31;
    let graph = lock(
        7,
        &[
            (5, 4, Normal, 3 | high),
            (4, 3, Build, 2 | high),
            (3, 2, Normal, 3),
            (2, 1, Dev, high | 1),
            (1, 0, Build, 1 | high),
            (0, 3, Normal, 2),
            (1, 3, Normal, high),
            (2, 0, Normal, 2 | high),
            (3, 5, Dev, 3),
            (6, 5, Build, 1),
            (4, 0, Dev, 2),
            (1, 4, Build, high),
        ],
    );
    let mut batch = Vec::new();
    for seed in 0..14 {
        for barrier in 0..14 {
            for target_platform in [31, 1, 0] {
                for host_platform in [0, 31, 1] {
                    for dev in [true, false] {
                        let p = profile(target_platform, host_platform, dev);
                        batch.push(case(p, &[seed], &[barrier], &[6, 5, 2, 3, 1, 0, 4, 2]));
                    }
                }
            }
        }
    }
    let run = evaluate(&graph, &batch).unwrap();
    assert_eq!(run.affected.len(), batch.len());
    for (i, scenario) in batch.iter().enumerate() {
        assert_eq!(run.affected[i], expected(&graph, scenario), "scenario {i}");
    }
    let again = evaluate(&graph, &batch).unwrap();
    assert_eq!(again.work, run.work);
}
