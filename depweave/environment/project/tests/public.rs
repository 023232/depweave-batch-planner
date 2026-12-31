use depweave::{evaluate, host, target, Dependency, Error, Kind, Lock, Profile, Scenario};

fn example() -> (Lock, Scenario) {
    let mut dependencies = Vec::new();
    for (owner, used, kind, platforms) in [
        (1, 0, Kind::Normal, 3),
        (2, 1, Kind::Build, 1),
        (3, 2, Kind::Dev, 1),
        (4, 2, Kind::Normal, 2),
    ] {
        dependencies.push(Dependency {
            owner,
            used,
            kind,
            platforms,
        });
    }
    let lock = Lock {
        packages: 5,
        dependencies,
    };
    let scenario = Scenario {
        profile: Profile {
            target: 0,
            host: 1,
            dev: true,
        },
        changed: vec![host(0)],
        barriers: vec![],
        roots: vec![3, 1, 2, 3, 4],
    };
    (lock, scenario)
}

#[test]
fn release_list() {
    let (lock, full) = example();
    let mut pinned = full.clone();
    pinned.barriers = vec![host(1)];
    let mut local = full.clone();
    local.changed = vec![target(0)];
    let mut prod = full.clone();
    prod.profile.dev = false;
    let run = evaluate(&lock, &[full, pinned, local, prod]).unwrap();
    assert_eq!(run.affected, vec![vec![3, 2, 3], vec![], vec![1], vec![2]]);
}

#[test]
fn cycle_terminates() {
    let (mut lock, mut scenario) = example();
    lock.dependencies.push(Dependency {
        owner: 0,
        used: 1,
        kind: Kind::Normal,
        platforms: 1,
    });
    scenario.changed = vec![target(1)];
    scenario.roots = vec![0, 1];
    assert_eq!(
        evaluate(&lock, &[scenario]).unwrap().affected,
        vec![vec![0, 1]]
    );
}

#[test]
fn empty_batch() {
    let (lock, _) = example();
    let run = evaluate(&lock, &[]).unwrap();
    assert!(run.affected.is_empty());
    assert_eq!(run.work.sends, 0);
}

#[test]
fn input_checked_before_execution() {
    let (lock, first) = example();
    let mut last = first.clone();
    last.profile.host = 32;
    assert_eq!(evaluate(&lock, &[first, last]), Err(Error::InvalidInput));
}
