use depweave::{evaluate, host, target, Dependency, Error, Kind, Lock, Profile, Scenario};

fn graph(n: usize, edges: &[(usize, usize, Kind, u32)]) -> Lock {
    let dependencies = edges
        .iter()
        .map(|&(owner, used, kind, platforms)| Dependency {
            owner,
            used,
            kind,
            platforms,
        })
        .collect();
    Lock {
        packages: n,
        dependencies,
    }
}

fn case(n: usize, changed: &[usize]) -> Scenario {
    Scenario {
        profile: Profile {
            target: 0,
            host: 1,
            dev: false,
        },
        changed: changed.to_vec(),
        barriers: vec![],
        roots: (0..n).collect(),
    }
}

#[test]
fn host_tool_propagates_through_host_tool() {
    let lock = graph(3, &[(1, 0, Kind::Build, 2), (2, 1, Kind::Build, 1)]);
    let batch = [case(3, &[host(0)]), case(3, &[target(0)])];
    assert_eq!(
        evaluate(&lock, &batch).unwrap().affected,
        vec![vec![2], vec![0]]
    );
}

#[test]
fn target_change_cannot_rebuild_a_build_dependency() {
    let lock = graph(2, &[(1, 0, Kind::Build, 1)]);
    let s = case(2, &[target(0)]);
    assert_eq!(evaluate(&lock, &[s]).unwrap().affected, vec![vec![0]]);
}

#[test]
fn development_does_not_create_a_host_edge() {
    let lock = graph(3, &[(1, 0, Kind::Dev, 3), (2, 1, Kind::Build, 1)]);
    let off = case(3, &[target(0), host(0)]);
    let mut on = off.clone();
    on.profile.dev = true;
    let run = evaluate(&lock, &[off, on]).unwrap();
    assert_eq!(run.affected, vec![vec![0], vec![0, 1]]);
}

#[test]
fn normal_edges_follow_the_owners_platform() {
    let lock = graph(3, &[(1, 0, Kind::Normal, 2), (2, 1, Kind::Build, 1)]);
    let s = case(3, &[target(0), host(0)]);
    assert_eq!(evaluate(&lock, &[s]).unwrap().affected, vec![vec![0, 2]]);
}

#[test]
fn pinned_seed_wins_even_with_repetitions() {
    let lock = graph(2, &[(1, 0, Kind::Normal, 1)]);
    let mut s = case(2, &[target(0), target(0)]);
    s.barriers = vec![target(0), target(0)];
    assert!(evaluate(&lock, &[s]).unwrap().affected[0].is_empty());
}

#[test]
fn pinned_intermediate_preserves_the_other_path() {
    let lock = graph(
        4,
        &[
            (1, 0, Kind::Normal, 1),
            (2, 0, Kind::Normal, 1),
            (3, 1, Kind::Normal, 1),
            (3, 2, Kind::Normal, 1),
        ],
    );
    let mut one = case(4, &[target(0)]);
    one.barriers.push(target(1));
    let mut both = one.clone();
    both.barriers.push(target(2));
    assert_eq!(
        evaluate(&lock, &[one, both]).unwrap().affected,
        vec![vec![0, 2, 3], vec![0]]
    );
}

#[test]
fn routes_into_a_cycle_can_arrive_in_separate_rounds() {
    let lock = graph(
        5,
        &[
            (1, 2, Kind::Normal, 1),
            (2, 1, Kind::Normal, 1),
            (2, 3, Kind::Normal, 1),
            (3, 0, Kind::Normal, 1),
            (4, 1, Kind::Normal, 1),
        ],
    );
    let mut blocked = case(5, &[target(0)]);
    blocked.barriers.push(target(1));
    let batch = [case(5, &[target(1)]), case(5, &[target(0)]), blocked];
    let rows = evaluate(&lock, &batch).unwrap().affected;
    assert_eq!(
        rows,
        vec![vec![1, 2, 4], vec![0, 1, 2, 3, 4], vec![0, 2, 3]]
    );
}

#[test]
fn masks_include_the_high_bit_and_parallel_edges() {
    let lock = graph(
        3,
        &[
            (1, 0, Kind::Normal, 0),
            (1, 0, Kind::Normal, 1 << 31),
            (1, 1, Kind::Normal, u32::MAX),
            (2, 1, Kind::Normal, 0),
        ],
    );
    let mut s = case(3, &[target(0)]);
    s.profile.target = 31;
    s.profile.host = 31;
    assert_eq!(evaluate(&lock, &[s]).unwrap().affected, vec![vec![0, 1]]);
}

#[test]
fn sparse_lanes_survive_bit_63_and_partial_waves() {
    let lock = graph(2, &[(1, 0, Kind::Normal, 1)]);
    let mut batch = vec![case(2, &[]); 131];
    let mut expected = vec![vec![]; 131];
    for i in [0, 63, 65, 127, 130] {
        batch[i].changed.push(target(0));
        expected[i] = vec![0, 1];
    }
    batch[64].barriers.push(target(1));
    assert_eq!(evaluate(&lock, &batch).unwrap().affected, expected);
}

#[test]
fn root_order_and_multiplicity_are_observable() {
    let lock = graph(3, &[]);
    let mut s = case(3, &[target(2), target(0), host(1)]);
    s.roots = vec![2, 2, 1, 0, 2];
    assert_eq!(
        evaluate(&lock, &[s]).unwrap().affected,
        vec![vec![2, 2, 0, 2]]
    );
}

#[test]
fn host_only_change_does_not_release_the_package() {
    let lock = graph(1, &[]);
    let mut s = case(1, &[host(0)]);
    s.profile.host = s.profile.target;
    assert!(evaluate(&lock, &[s]).unwrap().affected[0].is_empty());
}

#[test]
fn empty_graph_accepts_empty_queries_and_empty_batches() {
    let lock = graph(0, &[]);
    assert!(evaluate(&lock, &[]).unwrap().affected.is_empty());
    assert_eq!(
        evaluate(&lock, &[case(0, &[])]).unwrap().affected,
        vec![Vec::<usize>::new()]
    );
}

#[test]
fn reject_invalid_lock_even_without_a_batch() {
    let lock = graph(2, &[(0, 2, Kind::Dev, 0)]);
    assert_eq!(evaluate(&lock, &[]), Err(Error::InvalidInput));
}

#[test]
fn reject_out_of_range_barrier_and_root() {
    let lock = graph(1, &[]);
    let mut pinned = case(1, &[]);
    pinned.barriers.push(target(1));
    let mut root = case(1, &[]);
    root.roots.push(1);
    assert_eq!(evaluate(&lock, &[pinned]), Err(Error::InvalidInput));
    assert_eq!(evaluate(&lock, &[root]), Err(Error::InvalidInput));
}

#[test]
fn reject_invalid_profile_in_the_last_scenario() {
    let lock = graph(1, &[]);
    let first = case(1, &[target(0)]);
    let mut last = first.clone();
    last.profile.target = 32;
    assert_eq!(evaluate(&lock, &[first, last]), Err(Error::InvalidInput));
}

#[test]
fn reject_oversized_inputs_before_planning() {
    assert_eq!(
        evaluate(&graph(200_001, &[]), &[]),
        Err(Error::InvalidInput)
    );
    let batch = vec![case(1, &[]); 8193];
    assert_eq!(evaluate(&graph(1, &[]), &batch), Err(Error::InvalidInput));
}

#[test]
fn profile_changes_keep_batch_order() {
    let lock = graph(2, &[(1, 0, Kind::Normal, 2)]);
    let a = case(2, &[target(0)]);
    let mut b = a.clone();
    b.profile.target = 1;
    let batch = [b.clone(), a.clone(), b, a];
    let rows = evaluate(&lock, &batch).unwrap().affected;
    assert_eq!(rows, vec![vec![0, 1], vec![0], vec![0, 1], vec![0]]);
}

#[test]
fn deep_chain_meets_the_work_budget() {
    let n = 12_000;
    let edges: Vec<_> = (1..n).rev().map(|i| (i, i - 1, Kind::Normal, 3)).collect();
    let lock = graph(n, &edges);
    let mut query = case(0, &[target(0)]);
    query.roots = vec![n - 1];
    let run = evaluate(&lock, &vec![query; 64]).unwrap();
    assert_eq!(run.affected, vec![vec![n - 1]; 64]);
    assert!(run.work.waves <= 2);
    assert!(run.work.sends <= 4 * (n - 1) as u64);
}
