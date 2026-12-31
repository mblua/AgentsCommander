//! Physical operations for session context.

use std::io;
use std::path::{Path, PathBuf};

pub(crate) fn ensure_context_directory(path: impl AsRef<Path>) -> io::Result<()> {
    std::fs::create_dir_all(path)
}

pub(crate) fn canonical_context_source(path: impl AsRef<Path>) -> io::Result<PathBuf> {
    std::fs::canonicalize(path)
}

pub(crate) fn write_context_cache(
    path: impl AsRef<Path>,
    bytes: impl AsRef<[u8]>,
) -> io::Result<()> {
    std::fs::write(path, bytes)
}

/// Creates a new file. Fails if anything is already there, even a dangling link.
pub(crate) fn create_context_part(path: &Path, text: &str) -> io::Result<()> {
    use std::io::Write;
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?
        .write_all(text.as_bytes())
}

/// The first `max` bytes of a file, or fewer if it is shorter.
pub(crate) fn read_context_start(path: &Path, max: u64) -> io::Result<Vec<u8>> {
    use std::io::Read;
    let mut start = Vec::new();
    std::fs::File::open(path)?
        .take(max)
        .read_to_end(&mut start)?;
    Ok(start)
}

pub(crate) fn read_context_source(path: impl AsRef<Path>) -> io::Result<String> {
    std::fs::read_to_string(path)
}

pub(crate) fn inspect_context_source(path: impl AsRef<Path>) -> io::Result<std::fs::Metadata> {
    std::fs::symlink_metadata(path)
}

pub(crate) fn remove_context_entry(path: impl AsRef<Path>) -> io::Result<()> {
    std::fs::remove_file(path)
}

pub(crate) fn remove_context_link_directory(path: impl AsRef<Path>) -> io::Result<()> {
    std::fs::remove_dir(path)
}

pub(crate) fn context_source_exists(path: &Path) -> bool {
    path.exists()
}

pub(crate) fn context_cache_entry_is_file(path: &Path) -> bool {
    path.is_file()
}

pub(crate) fn context_cache_entries(path: impl AsRef<Path>) -> io::Result<ContextEntries> {
    std::fs::read_dir(path).map(ContextEntries)
}

pub(crate) struct ContextEntries(std::fs::ReadDir);
pub(crate) struct ContextEntry(std::fs::DirEntry);
impl Iterator for ContextEntries {
    type Item = io::Result<ContextEntry>;
    fn next(&mut self) -> Option<Self::Item> {
        self.0.next().map(|r| r.map(ContextEntry))
    }
}
impl ContextEntry {
    pub(crate) fn path(&self) -> PathBuf {
        self.0.path()
    }
    pub(crate) fn metadata(&self) -> io::Result<std::fs::Metadata> {
        self.0.metadata()
    }
}
