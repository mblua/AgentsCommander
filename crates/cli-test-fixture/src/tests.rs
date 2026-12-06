use super::*;

fn make_run(parent: &Path, age: Duration) -> PathBuf {
    let dir = parent.join(format!("{RUN_PREFIX}{}", Uuid::new_v4().simple()));
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("payload"), b"x").unwrap();
    let lock = File::create_new(dir.join(LOCK_FILE)).unwrap();
    lock.set_modified(SystemTime::now() - age).unwrap();
    dir
}

const OLD: Duration = Duration::from_secs(120);

#[test]
fn sweep_removes_unlocked_stale_run() {
    let parent = tempfile::tempdir().unwrap();
    let run = make_run(parent.path(), OLD);
    assert_eq!(sweep_stale_runs(parent.path()), 1);
    assert!(!run.exists());
}

#[test]
fn sweep_keeps_locked_run() {
    let parent = tempfile::tempdir().unwrap();
    let run = make_run(parent.path(), OLD);
    let holder = OpenOptions::new()
        .read(true)
        .write(true)
        .open(run.join(LOCK_FILE))
        .unwrap();
    holder.lock().unwrap();
    assert_eq!(sweep_stale_runs(parent.path()), 0);
    assert!(run.join("payload").exists());
}

#[test]
fn sweep_keeps_young_run() {
    let parent = tempfile::tempdir().unwrap();
    let run = make_run(parent.path(), Duration::ZERO);
    assert_eq!(sweep_stale_runs(parent.path()), 0);
    assert!(run.join("payload").exists());
}

#[test]
fn sweep_ignores_non_matching_entries() {
    let parent = tempfile::tempdir().unwrap();
    let hex = Uuid::new_v4().simple().to_string();
    let bad = make_run(parent.path(), OLD);
    let bad_name = parent.path().join(format!("{RUN_PREFIX}xyz"));
    fs::rename(&bad, &bad_name).unwrap();
    let other = parent.path().join(format!("ac-other-{hex}"));
    fs::create_dir(&other).unwrap();
    let file = parent.path().join(format!("{RUN_PREFIX}{hex}"));
    fs::write(&file, b"x").unwrap();
    let no_lock = parent
        .path()
        .join(format!("{RUN_PREFIX}{}", Uuid::new_v4().simple()));
    fs::create_dir(&no_lock).unwrap();
    assert_eq!(sweep_stale_runs(parent.path()), 0);
    for kept in [&bad_name, &other, &file, &no_lock] {
        assert!(kept.exists(), "{}", kept.display());
    }
}

#[test]
fn link_or_copy_with_falls_back_to_copy() {
    let dir = tempfile::tempdir().unwrap();
    let (src, dst) = (dir.path().join("src"), dir.path().join("dst"));
    fs::write(&src, b"product").unwrap();
    let failing = |_: &Path, _: &Path| Err(io::Error::other("no link"));
    assert_eq!(
        link_or_copy_with(&src, &dst, failing).unwrap(),
        Placement::Copied
    );
    assert_eq!(fs::read(&dst).unwrap(), b"product");
}

#[test]
fn link_or_copy_links_same_filesystem() {
    let dir = tempfile::tempdir().unwrap();
    let (src, dst) = (dir.path().join("src"), dir.path().join("dst"));
    fs::write(&src, b"product").unwrap();
    assert_eq!(link_or_copy(&src, &dst).unwrap(), Placement::Linked);
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let (a, b) = (fs::metadata(&src).unwrap(), fs::metadata(&dst).unwrap());
        assert_eq!((a.ino(), a.dev()), (b.ino(), b.dev()));
    }
}

#[test]
fn link_or_copy_never_writes_onto_existing_link() {
    let dir = tempfile::tempdir().unwrap();
    let (src, dst) = (dir.path().join("src"), dir.path().join("dst"));
    fs::write(&src, b"product").unwrap();
    assert_eq!(link_or_copy(&src, &dst).unwrap(), Placement::Linked);
    assert!(link_or_copy(&src, &dst).is_err());
    assert_eq!(fs::metadata(&src).unwrap().len(), 7);
    assert_eq!(fs::read(&dst).unwrap(), b"product");
}

#[test]
fn is_run_dir_name_accepts_only_prefix_and_32_hex() {
    let hex = "0123456789abcdef0123456789abcdef";
    assert!(is_run_dir_name(&format!("{RUN_PREFIX}{hex}")));
    assert!(!is_run_dir_name(&format!(
        "{RUN_PREFIX}{}",
        hex.to_uppercase()
    )));
    assert!(!is_run_dir_name(&format!("{RUN_PREFIX}{}", &hex[1..])));
    assert!(!is_run_dir_name(&format!("{RUN_PREFIX}{hex}0")));
    assert!(!is_run_dir_name(&format!("ac-other-{hex}")));
}
