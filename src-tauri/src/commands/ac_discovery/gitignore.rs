//! Discovery-side entry points that keep the Project AC Root `.gitignore` complete.
//!
//! Settings lookup and file writes live in `config::projects`.

use std::path::Path;

pub(crate) use crate::config::projects::ensure_ac_root_gitignore;

/// Ensure root exclusions using the already-resolved instructions filenames.
pub(crate) fn ensure_ac_root_gitignore_with_names(
    ac_root: &Path,
    configured: &[String],
) -> Result<(), String> {
    crate::config::projects::ac_root_gitignore::ensure_ac_root_gitignore_with_names(
        ac_root, configured,
    )
}
