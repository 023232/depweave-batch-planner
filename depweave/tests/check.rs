//! This executable is compiled separately against the submitted library.
//! No input text or executable path is supplied by that library.

mod cases;
mod oracle;
mod workloads;

use depweave::{evaluate, Error, Lock, Scenario};

#[derive(Default)]
struct Check {
    count: usize,
    failure: Option<(usize, &'static str, usize)>,
    work: Option<(usize, usize, u64, u64)>,
}

impl Check {
    fn invalid(&mut self, lock: &Lock, batch: &[Scenario]) {
        self.count += 1;
        if self.failure.is_none() && evaluate(lock, batch) != Err(Error::InvalidInput) {
            self.failure = Some((self.count, "invalid-input", 0));
        }
    }

    fn valid(&mut self, lock: &Lock, batch: &[Scenario]) {
        self.compare(lock, batch, false);
    }

    fn compare(&mut self, lock: &Lock, batch: &[Scenario], measure: bool) {
        self.count += 1;
        if self.failure.is_some() {
            return;
        }
        let expected = oracle::solve(lock, batch);
        let Ok(run) = evaluate(lock, batch) else {
            self.failure = Some((self.count, "unexpected-error", 0));
            return;
        };
        if run.affected != expected.rows {
            let row = run
                .affected
                .iter()
                .zip(&expected.rows)
                .position(|(a, b)| a != b)
                .unwrap_or_else(|| run.affected.len().min(expected.rows.len()));
            self.failure = Some((self.count, "affected", row));
            return;
        }
        if measure {
            self.work = Some((
                run.work.waves,
                expected.wave_limit,
                run.work.sends,
                expected.send_limit,
            ));
            if run.work.waves > expected.wave_limit || run.work.sends > expected.send_limit {
                return;
            }
        }
        if evaluate(lock, batch).as_ref() != Ok(&run) {
            self.failure = Some((self.count, "replay", 0));
        }
    }

    fn bench(&mut self, (lock, batch): workloads::Workload, relabel: bool) {
        assert!(lock.dependencies.iter().all(|d| d.owner / 2 >= d.used / 2));
        let (lock, batch) = if relabel {
            workloads::relabel((lock, batch))
        } else {
            (lock, batch)
        };
        self.compare(&lock, &batch, true);
    }

    fn report(self) {
        if let Some((case, reason, row)) = self.failure {
            println!("FAIL {case} {reason} {row}");
        } else if let Some((waves, wave_limit, sends, send_limit)) = self.work {
            println!(
                "OK {} {waves} {wave_limit} {sends} {send_limit}",
                self.count
            );
        } else {
            println!("OK {}", self.count);
        }
    }
}

fn main() {
    let group = std::env::args().nth(1).expect("missing fixture group");
    let mut check = Check::default();
    match group.as_str() {
        "roles" => cases::roles(&mut check),
        "cycles" => cases::cycles(&mut check),
        "boundaries" => cases::boundaries(&mut check),
        "lanes" => cases::lanes(&mut check),
        "differential" => cases::differential(&mut check),
        "probe" => check.bench(workloads::probe(), false),
        "staggered" => check.bench(workloads::staggered(), true),
        "islands" => check.bench(workloads::islands(), true),
        "switchboard" => check.bench(workloads::switchboard(), true),
        "paired" => check.bench(workloads::paired(), true),
        _ => panic!("unknown fixture group"),
    }
    check.report();
}
