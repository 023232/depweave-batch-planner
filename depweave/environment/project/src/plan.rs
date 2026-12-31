//! Schedule the impact closure for a batch of lockfile changes.

use crate::kernel::{Graph, Runner};
use crate::{Error, Profile};

/// Execute each change independently until a complete pass makes no progress.
pub(crate) fn schedule(
    graph: &Graph,
    profiles: &[Profile],
    runner: &mut Runner<'_>,
) -> Result<(), Error> {
    for (id, &profile) in profiles.iter().enumerate() {
        let mut wave = runner.open(&[id])?;
        if !wave.seeds().is_empty() {
            loop {
                let mut changed = false;
                for (index, link) in graph.links.iter().enumerate() {
                    if link.enabled(profile) {
                        changed |= wave.send(index)?;
                    }
                }
                if !changed {
                    break;
                }
            }
        }
        wave.finish();
    }
    Ok(())
}
