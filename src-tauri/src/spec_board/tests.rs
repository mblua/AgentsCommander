use super::*;
use crate::spec_board::types::SpecBoardSnapshotSource;
use tempfile::TempDir;

#[tokio::test]
async fn snapshot_directory_errors_preserve_non_not_found() {
    let tmp = TempDir::new().unwrap();
    let dir = tmp.path().join("snapshots");
    assert!(list_snapshots_from_dir(&dir).await.unwrap().is_empty());
    tokio::fs::create_dir_all(&dir).await.unwrap();
    let snapshot = SnapshotFile {
        id: "known-id".into(),
        label: "Initial 1".into(),
        created_at_ms: 42,
        sequence: 1,
        source: SpecBoardSnapshotSource::Initial,
        content: "flowchart TD\nA-->B\n".into(),
        path: None,
        hash: "known-hash".into(),
    };
    tokio::fs::write(
        dir.join("42-000001-initial.json"),
        serde_json::to_vec_pretty(&snapshot).unwrap(),
    )
    .await
    .unwrap();
    let listed = list_snapshots_from_dir(&dir).await.unwrap();
    assert_eq!(listed.len(), 1);
    let actual = &listed[0];
    assert_eq!(actual.id, "known-id");
    assert_eq!(actual.label, "Initial 1");
    assert_eq!(actual.created_at_ms, 42);
    assert_eq!(actual.source, SpecBoardSnapshotSource::Initial);
    assert_eq!(actual.content, "flowchart TD\nA-->B\n");
    assert_eq!(actual.hash, "known-hash");

    let invalid = tmp.path().join("invalid\0path");
    let error = tokio::fs::read_dir(&invalid).await.unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
    assert_eq!(
        list_snapshots_from_dir(&invalid).await.unwrap_err(),
        format!("Failed to read snapshot directory: {error}")
    );
}

#[tokio::test]
async fn snapshot_pruning_preserves_count_and_total_without_mtime_assumptions() {
    let tmp = TempDir::new().unwrap();
    let dir = tmp.path();
    let contents = b"known snapshot bytes";
    for index in 0..105 {
        tokio::fs::write(dir.join(format!("{index}.json")), contents)
            .await
            .unwrap();
    }
    prune_snapshots(dir).await.unwrap();
    let files = filesystem::snapshot_file_metadata(dir).await.unwrap();
    assert_eq!(files.len(), 100);
    assert_eq!(
        files.iter().map(|(_, len, _)| *len).sum::<u64>(),
        100 * contents.len() as u64
    );
    for (path, _, _) in files {
        assert_eq!(tokio::fs::read(path).await.unwrap(), contents);
    }
}

#[tokio::test]
async fn read_open_spec_keeps_invalid_utf8_text() {
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("spec.md");
    tokio::fs::write(&path, [0xff, 0xfe]).await.unwrap();
    assert_eq!(
        read_open_spec(&path).await.unwrap_err(),
        "Spec file must be valid UTF-8"
    );
}

#[tokio::test]
async fn read_saved_spec_keeps_invalid_utf8_text() {
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("spec.md");
    tokio::fs::write(&path, [0xff, 0xfe]).await.unwrap();
    assert_eq!(
        read_saved_spec(&path).await.unwrap_err(),
        "Saved spec file is not UTF-8"
    );
}

#[test]
fn spec_text_errors_keep_utf8_source() {
    let cases = [
        (
            SpecTextError::Open(String::from_utf8(vec![0xff]).unwrap_err()),
            "Spec file must be valid UTF-8",
        ),
        (
            SpecTextError::Saved(String::from_utf8(vec![0xff]).unwrap_err()),
            "Saved spec file is not UTF-8",
        ),
    ];
    for (err, text) in cases {
        assert_eq!(err.to_string(), text);
        let source = std::error::Error::source(&err).expect("source kept");
        assert!(source.is::<std::string::FromUtf8Error>());
    }
}

#[tokio::test]
async fn new_document_and_save_folders_leave_old_mermaid_folders_alone() {
    let tmp = TempDir::new().unwrap();
    let old = [
        tmp.path()
            .join(".ac/mermaids/snapshots/old/1-000001-open.json"),
        tmp.path().join("specs/mermaids/old.mmd"),
    ];
    for path in &old {
        tokio::fs::create_dir_all(path.parent().unwrap())
            .await
            .unwrap();
        tokio::fs::write(path, "old").await.unwrap();
    }
    let root = std::fs::canonicalize(tmp.path()).unwrap();

    let (snapshots, drafts) = initialize_document_dirs(&root, "doc").await.unwrap();
    assert_eq!(snapshots, root.join(".ac/spec-board/snapshots/doc"));
    assert_eq!(drafts, root.join(".ac/spec-board/drafts/doc"));
    let save_dir = prepare_default_spec_directory(&root).await.unwrap();
    assert_eq!(save_dir, root.join("specs"));
    for path in &old {
        assert_eq!(tokio::fs::read_to_string(path).await.unwrap(), "old");
    }
}

#[tokio::test]
async fn resolved_file_must_be_markdown() {
    let tmp = TempDir::new().unwrap();
    let root = std::fs::canonicalize(tmp.path()).unwrap();
    let requested = root.join("requested.md");
    let refused = Some("Spec board supports only .md files");
    for (name, expected) in [
        ("old.mmd", refused),
        ("notes.txt", refused),
        ("real.md", None),
    ] {
        let error = paths::accept_resolved_path(&requested, root.join(name), vec![root.clone()])
            .await
            .err();
        assert_eq!(error.as_deref(), expected, "{name}");
    }
}
