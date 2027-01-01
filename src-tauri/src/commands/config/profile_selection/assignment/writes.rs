//! `ProfileAssignmentWrites`: what the write phase of one profile assignment did.
//! Data only; `assignment` fills it and `publication` turns it into the result and payload.

use std::collections::BTreeSet;

use super::super::wire::ProfileAssignmentError;

pub(crate) struct ProfileAssignmentWrites {
    pub(super) updated_replica_paths: Vec<String>,
    pub(super) newly_protected_paths: Vec<String>,
    pub(super) skipped_locked_paths: Vec<String>,
    pub(super) invalid_paths: Vec<String>,
    pub(super) write_succeeded_keys: BTreeSet<String>,
    pub(super) errors: Vec<ProfileAssignmentError>,
    pub(super) warnings: Vec<String>,
    pub(super) force_applied: bool,
}
