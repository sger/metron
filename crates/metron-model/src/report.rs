//! A [`Snapshot`] as `metron top --json` and `--ndjson` print it.
//! `docs/json.md` describes every field.

use metron_sampler::Snapshot;
use serde::Serialize;

/// Version of the output. Within one version fields are only added. The
/// history files have a version of their own ([`crate::history::SCHEMA`]).
pub const SCHEMA: u32 = 1;

/// The snapshot's own fields, after the versions.
#[derive(Debug, Clone, Serialize)]
pub struct Report<'a> {
    pub schema: u32,
    /// The Metron version that wrote it.
    pub metron: &'a str,
    #[serde(flatten)]
    pub snapshot: &'a Snapshot,
}

impl<'a> Report<'a> {
    pub fn new(version: &'a str, snapshot: &'a Snapshot) -> Self {
        Self {
            schema: SCHEMA,
            metron: version,
            snapshot,
        }
    }
}
