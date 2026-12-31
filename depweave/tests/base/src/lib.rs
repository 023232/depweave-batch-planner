#![forbid(unsafe_code)]

//! Batched reverse-dependency impact analysis for an already resolved lockfile.

mod kernel;
mod plan;

pub use kernel::evaluate;

/// Unit IDs keep the target build and the host build of each package separate.
pub fn target(package: usize) -> usize {
    2 * package
}

pub fn host(package: usize) -> usize {
    2 * package + 1
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Kind {
    Normal,
    Build,
    Dev,
}

/// An entry in the lockfile, directed from the owner to its prerequisite.
#[derive(Clone, Copy, Debug)]
pub struct Dependency {
    pub owner: usize,
    pub used: usize,
    pub kind: Kind,
    pub platforms: u32,
}

#[derive(Clone, Debug)]
pub struct Lock {
    pub packages: usize,
    pub dependencies: Vec<Dependency>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct Profile {
    pub target: u8,
    pub host: u8,
    pub dev: bool,
}

#[derive(Clone, Debug)]
pub struct Scenario {
    pub profile: Profile,
    /// Unit IDs whose resolved artifacts changed.
    pub changed: Vec<usize>,
    /// Unit IDs with a pinned, reusable artifact.
    pub barriers: Vec<usize>,
    /// Requested release packages, in caller order.
    pub roots: Vec<usize>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Work {
    pub waves: usize,
    pub sends: u64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Run {
    pub affected: Vec<Vec<usize>>,
    pub work: Work,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    InvalidInput,
    InvalidPlan,
}
