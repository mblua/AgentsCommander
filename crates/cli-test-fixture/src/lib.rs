//! Test-only helper for the `src-tauri` CLI integration tests (#4932).
//!
//! Each test gets its own fixture dir with the product binary at the same path
//! and name as before, but as a hard link of one shared source file instead of
//! a full copy. A hard link keeps `current_exe()` at the per-test path (a
//! symlink would resolve to the target and break config isolation).
//!
//! All fixtures live under one run root per test process,
//! `<temp_dir>/ac-cli-run-<16 hex>/`, which holds an exclusive lock on
//! `run.lock` for the whole process life. The next process removes roots whose
//! lock is free and older than [`STALE_GRACE`], so a killed run cannot leave
//! gigabytes behind. Names are short (#4932 AC-4932-002): fixture paths
//! must stay within Windows `MAX_PATH` for the deepest test git repos. Never
//! used by product code.

use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, SystemTime};

use uuid::Uuid;

/// Name prefix of a run root under `temp_dir()`.
pub const RUN_PREFIX: &str = "ac-cli-run-";
/// Lock file inside each run root.
pub const LOCK_FILE: &str = "run.lock";
/// Hex digits after [`RUN_PREFIX`] in a run root name.
pub const RUN_HEX_LEN: usize = 16;
/// A free run lock must be at least this old before its root is swept.
pub const STALE_GRACE: Duration = Duration::from_secs(60);

static SPAWN_LOCK: Mutex<()> = Mutex::new(());
static ROOT: OnceLock<RunRoot> = OnceLock::new();
static NEXT_FIXTURE: AtomicUsize = AtomicUsize::new(0);
static STATE: Mutex<State> = Mutex::new(State {
    live: 0,
    product: None,
    source: None,
});

struct RunRoot {
    dir: PathBuf,
    _lock: File,
}

struct State {
    live: usize,
    product: Option<PathBuf>,
    source: Option<PathBuf>,
}

/// How a file was placed.
#[derive(Debug, PartialEq, Eq)]
pub enum Placement {
    Linked,
    Copied,
}

/// Serializes binary writes and child spawns (guards against `ETXTBSY`).
pub fn spawn_lock() -> MutexGuard<'static, ()> {
    SPAWN_LOCK.lock().unwrap_or_else(PoisonError::into_inner)
}

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// This process's run root; created (after a stale sweep) on first use.
pub fn run_root() -> &'static Path {
    &ROOT.get_or_init(create_run_root).dir
}

fn create_run_root() -> RunRoot {
    let parent = std::env::temp_dir();
    sweep_stale_runs(&parent);
    let dir = parent.join(run_dir_name());
    if let Err(e) = fs::create_dir_all(&dir) {
        panic!("create run root {}: {e}", dir.display());
    }
    let lock_path = dir.join(LOCK_FILE);
    let lock = match File::create_new(&lock_path) {
        Ok(file) => file,
        Err(e) => panic!("create {}: {e}", lock_path.display()),
    };
    if let Err(e) = lock.lock() {
        panic!("lock {}: {e}", lock_path.display());
    }
    RunRoot { dir, _lock: lock }
}

/// `ac-cli-run-` plus [`RUN_HEX_LEN`] random lowercase hex digits.
fn run_dir_name() -> String {
    let hex = Uuid::new_v4().simple().to_string();
    format!("{RUN_PREFIX}{}", &hex[..RUN_HEX_LEN])
}

/// A per-test directory under the run root; removed on drop.
pub struct Fixture(PathBuf);

impl Fixture {
    /// The dir is `<run root>/<n>`, `n` unique in this process. `_prefix` is
    /// kept for call-site compatibility only; it is not part of the path.
    pub fn new(_prefix: &str) -> Self {
        let n = NEXT_FIXTURE.fetch_add(1, Ordering::Relaxed);
        let dir = run_root().join(n.to_string());
        if let Err(e) = fs::create_dir_all(&dir) {
            panic!("create tmp dir {}: {e}", dir.display());
        }
        state().live += 1;
        Self(dir)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
        let mut state = state();
        state.live = state.live.saturating_sub(1);
        if state.live == 0
            && let Some(source) = state.source.take()
        {
            let _ = fs::remove_file(source);
        }
    }
}

/// Places `product` at `dir/name` as a hard link of this process's shared
/// source (one copy at most per process) and returns the placed path.
pub fn place_binary(product: &Path, dir: &Path, name: &str) -> PathBuf {
    let mut state = state();
    match &state.product {
        Some(known) if known != product => {
            panic!(
                "one product per process: {} vs {}",
                known.display(),
                product.display()
            )
        }
        Some(_) => {}
        None => state.product = Some(product.to_path_buf()),
    }
    let source = match state.source.clone() {
        Some(source) => source,
        None => {
            let source = fresh_source(product);
            state.source = Some(source.clone());
            source
        }
    };
    let dst = dir.join(name);
    if let Err(e) = link_or_copy(&source, &dst) {
        panic!("place {} -> {}: {e}", source.display(), dst.display());
    }
    if state.live == 0
        && let Some(source) = state.source.take()
    {
        let _ = fs::remove_file(source);
    }
    dst
}

fn fresh_source(product: &Path) -> PathBuf {
    let bin = run_root().join("bin");
    if let Err(e) = fs::create_dir_all(&bin) {
        panic!("create {}: {e}", bin.display());
    }
    let name = product.file_name().expect("product file name");
    let source = bin.join(name);
    match fs::remove_file(&source) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => panic!("remove stale source {}: {e}", source.display()),
    }
    if let Err(e) = link_or_copy(product, &source) {
        panic!(
            "place source {} -> {}: {e}",
            product.display(),
            source.display()
        );
    }
    source
}

/// Hard-links `src` to `dst`; if linking fails, copies into a new `dst`.
/// Never writes onto an existing `dst`.
pub fn link_or_copy(src: &Path, dst: &Path) -> io::Result<Placement> {
    link_or_copy_with(src, dst, fs::hard_link)
}

fn link_or_copy_with<'a>(
    src: &'a Path,
    dst: &'a Path,
    link: impl FnOnce(&'a Path, &'a Path) -> io::Result<()>,
) -> io::Result<Placement> {
    if link(src, dst).is_ok() {
        return Ok(Placement::Linked);
    }
    let _guard = spawn_lock();
    let mut out = OpenOptions::new().write(true).create_new(true).open(dst)?;
    let mut input = File::open(src)?;
    io::copy(&mut input, &mut out)?;
    out.set_permissions(input.metadata()?.permissions())?;
    drop(out);
    Ok(Placement::Copied)
}

/// Removes stale run roots directly under `parent`; returns how many.
/// Only real dirs named `ac-cli-run-<16 lowercase hex>` whose `run.lock` is
/// older than [`STALE_GRACE`] and not locked by a live process are removed.
pub fn sweep_stale_runs(parent: &Path) -> usize {
    let Ok(entries) = fs::read_dir(parent) else {
        return 0;
    };
    entries.flatten().filter(sweep_entry).count()
}

fn sweep_entry(entry: &fs::DirEntry) -> bool {
    let is_dir = entry.file_type().is_ok_and(|t| t.is_dir());
    let named = entry.file_name().to_str().is_some_and(is_run_dir_name);
    if !is_dir || !named {
        return false;
    }
    let path = entry.path();
    let Ok(lock) = OpenOptions::new()
        .read(true)
        .write(true)
        .open(path.join(LOCK_FILE))
    else {
        return false;
    };
    let old = lock
        .metadata()
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| SystemTime::now().duration_since(t).ok())
        .is_some_and(|age| age >= STALE_GRACE);
    if !old || lock.try_lock().is_err() {
        return false;
    }
    drop(lock);
    fs::remove_dir_all(path).is_ok()
}

fn is_run_dir_name(name: &str) -> bool {
    name.strip_prefix(RUN_PREFIX).is_some_and(|hex| {
        hex.len() == RUN_HEX_LEN
            && hex
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    })
}

#[cfg(test)]
mod tests;
