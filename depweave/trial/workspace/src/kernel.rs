//! The executor owns the lane state, counters, and release report.
//! A planner can choose an execution order but cannot submit answers directly.

use crate::{host, target, Error, Kind, Lock, Profile, Run, Scenario, Work};

#[derive(Clone, Copy, Debug)]
pub(crate) struct Link {
    pub from: usize,
    pub to: usize,
    pub platforms: u32,
    pub dev_only: bool,
}

impl Link {
    pub fn enabled(&self, p: Profile) -> bool {
        let platform = if self.to & 1 == 0 { p.target } else { p.host };
        (!self.dev_only || p.dev) && self.platforms & (1 << platform) != 0
    }
}

pub(crate) struct Graph {
    pub units: usize,
    pub links: Vec<Link>,
}

fn expand(lock: &Lock) -> Result<Graph, Error> {
    let units = lock.packages.checked_mul(2).ok_or(Error::InvalidInput)?;
    if lock.packages > 200_000 || lock.dependencies.len() > 600_000 {
        return Err(Error::InvalidInput);
    }
    let mut links = Vec::new();
    for dep in &lock.dependencies {
        if dep.owner >= lock.packages || dep.used >= lock.packages {
            return Err(Error::InvalidInput);
        }
        let mut link = |from, to| {
            links.push(Link {
                from,
                to,
                platforms: dep.platforms,
                dev_only: dep.kind == Kind::Dev,
            });
        };
        match dep.kind {
            Kind::Normal => {
                link(target(dep.used), target(dep.owner));
                link(host(dep.used), host(dep.owner));
            }
            Kind::Build => {
                link(host(dep.used), target(dep.owner));
                link(host(dep.used), host(dep.owner));
            }
            Kind::Dev => link(target(dep.used), target(dep.owner)),
        }
    }
    Ok(Graph { units, links })
}

fn validate(graph: &Graph, batch: &[Scenario]) -> Result<Vec<Profile>, Error> {
    if batch.len() > 8192 {
        return Err(Error::InvalidInput);
    }
    let mut profiles = Vec::with_capacity(batch.len());
    let mut entries = 0usize;
    for s in batch {
        entries += s.changed.len() + s.barriers.len() + s.roots.len();
        if entries > 1_000_000
            || s.profile.target >= 32
            || s.profile.host >= 32
            || s.changed
                .iter()
                .chain(&s.barriers)
                .any(|&i| i >= graph.units)
            || s.roots.iter().any(|&i| i >= graph.units / 2)
        {
            return Err(Error::InvalidInput);
        }
        profiles.push(s.profile);
    }
    Ok(profiles)
}

pub(crate) struct Runner<'a> {
    graph: &'a Graph,
    batch: &'a [Scenario],
    reached: Vec<u64>,
    pinned: Vec<u64>,
    touched: Vec<usize>,
    served: Vec<bool>,
    unfinished: bool,
    report: Run,
}

pub(crate) struct Wave<'r, 'a> {
    runner: &'r mut Runner<'a>,
    ids: Vec<usize>,
    seeds: Vec<usize>,
    dev: u64,
    lanes: [[u64; 32]; 2],
    active: [u32; 2],
    uniform: Option<Profile>,
}

impl<'a> Runner<'a> {
    fn touch(&mut self, u: usize) {
        if self.reached[u] | self.pinned[u] == 0 {
            self.touched.push(u);
        }
    }

    /// Claim 1..=64 distinct scenarios. Every claim must be finished.
    pub fn open(&mut self, ids: &[usize]) -> Result<Wave<'_, 'a>, Error> {
        if self.unfinished || ids.is_empty() || ids.len() > 64 {
            return Err(Error::InvalidPlan);
        }
        self.unfinished = true;
        let mut seeds = Vec::new();
        let mut lanes = [[0u64; 32]; 2];
        let mut active = [0u32; 2];
        let mut dev = 0;
        for (slot, &id) in ids.iter().enumerate() {
            if id >= self.batch.len() || self.served[id] {
                return Err(Error::InvalidPlan);
            }
            self.served[id] = true;
            let s = &self.batch[id];
            let bit = 1u64 << slot;
            for (side, p) in [s.profile.target, s.profile.host].into_iter().enumerate() {
                lanes[side][p as usize] |= bit;
                active[side] |= 1 << p;
            }
            if s.profile.dev {
                dev |= bit;
            }
            for &u in &s.barriers {
                self.touch(u);
                self.pinned[u] |= bit;
            }
            for &u in &s.changed {
                if self.pinned[u] & bit != 0 {
                    continue;
                }
                if self.reached[u] == 0 {
                    self.touch(u);
                    seeds.push(u);
                }
                self.reached[u] |= bit;
            }
        }
        let first = self.batch[ids[0]].profile;
        let uniform = ids
            .iter()
            .all(|&i| self.batch[i].profile == first)
            .then_some(first);
        self.report.work.waves += 1;
        Ok(Wave {
            runner: self,
            ids: ids.to_vec(),
            seeds,
            dev,
            lanes,
            active,
            uniform,
        })
    }
}

impl Wave<'_, '_> {
    /// Deduplicated union of initial reached units in this wave.
    pub fn seeds(&self) -> &[usize] {
        &self.seeds
    }

    /// Attempt one link for all lanes. Return true iff any destination bit changed.
    pub fn send(&mut self, id: usize) -> Result<bool, Error> {
        let r = &mut self.runner;
        let link = r.graph.links.get(id).ok_or(Error::InvalidPlan)?;
        r.report.work.sends += 1;
        let mut delta = r.reached[link.from] & !(r.pinned[link.to] | r.reached[link.to]);
        if delta == 0 {
            return Ok(false);
        }
        if let Some(profile) = self.uniform {
            if !link.enabled(profile) {
                return Ok(false);
            }
        } else {
            let side = link.to & 1;
            let mut mask = link.platforms & self.active[side];
            let mut allowed = 0;
            while mask != 0 {
                allowed |= self.lanes[side][mask.trailing_zeros() as usize];
                mask &= mask - 1;
            }
            delta &= allowed;
            if link.dev_only {
                delta &= self.dev;
            }
            if delta == 0 {
                return Ok(false);
            }
        }
        let to = link.to;
        r.touch(to);
        r.reached[to] |= delta;
        Ok(true)
    }

    /// Commit only the caller's requested release packages and recycle touched rows.
    pub fn finish(self) {
        let r = self.runner;
        for (slot, &id) in self.ids.iter().enumerate() {
            let bit = 1u64 << slot;
            for &root in &r.batch[id].roots {
                if r.reached[target(root)] & bit != 0 {
                    r.report.affected[id].push(root);
                }
            }
        }
        for u in r.touched.drain(..) {
            r.reached[u] = 0;
            r.pinned[u] = 0;
        }
        r.unfinished = false;
    }
}

/// Evaluate a batch without retaining any state between calls.
pub fn evaluate(lock: &Lock, batch: &[Scenario]) -> Result<Run, Error> {
    let graph = expand(lock)?;
    let profiles = validate(&graph, batch)?;
    let mut runner = Runner {
        graph: &graph,
        batch,
        reached: vec![0; graph.units],
        pinned: vec![0; graph.units],
        touched: Vec::new(),
        served: vec![false; batch.len()],
        unfinished: false,
        report: Run {
            affected: vec![Vec::new(); batch.len()],
            work: Work { waves: 0, sends: 0 },
        },
    };
    crate::plan::schedule(&graph, &profiles, &mut runner)?;
    if runner.unfinished || runner.served.contains(&false) {
        return Err(Error::InvalidPlan);
    }
    Ok(runner.report)
}
