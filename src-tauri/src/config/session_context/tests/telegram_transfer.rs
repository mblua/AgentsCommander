use super::*;

const HEADING: &str = "## Telegram transfer";

const REQUIRED_TOKENS: &[&str] = &[
    HEADING,
    "telegram-transfer",
    "--to",
    "--detach",
    "--from",
    "--bot-id",
    "--bot-label",
    "--note",
    "live PTY; no wake",
    "agentscommander://root-agent",
    "agentscommander://temp-room/trNN",
];

fn assert_telegram_transfer_section_once(content: &str) {
    assert_eq!(content.matches(HEADING).count(), 1, "{content}");
    let manual = content
        .find("## Manual context clear")
        .expect("manual clear heading");
    let transfer = content.find(HEADING).expect("telegram transfer heading");
    assert!(
        manual < transfer,
        "telegram transfer must appear after manual context clear"
    );
    for token in REQUIRED_TOKENS {
        assert!(content.contains(token), "missing {token:?}");
    }
}

struct TempRoomFixture {
    room_dir: PathBuf,
    cache_file: PathBuf,
}

impl TempRoomFixture {
    fn create(slot: u32) -> Self {
        let base = crate::config::config_dir().expect("config dir");
        let name = crate::config::temp_rooms::temp_room_dir_name(slot);
        let room_dir = base.join(&name);
        let cache_file = base
            .join(CONTEXT_CACHE_DIR_NAME)
            .join(format!("ac-context-{name}.md"));
        let _ = std::fs::remove_dir_all(&room_dir);
        let _ = std::fs::remove_file(&cache_file);
        std::fs::create_dir_all(&room_dir).expect("create temp room");
        Self {
            room_dir,
            cache_file,
        }
    }
}

impl Drop for TempRoomFixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.room_dir);
        let _ = std::fs::remove_file(&self.cache_file);
    }
}

#[test]
fn telegram_transfer_section_is_concise_and_complete() {
    let section = super::super::default_context::TELEGRAM_TRANSFER_SECTION;
    assert_eq!(section.len(), 733);
    assert!(section.len() <= 750);
    for token in REQUIRED_TOKENS {
        assert!(section.contains(token), "missing {token:?}");
    }
}

#[test]
fn root_agent_materialized_context_includes_telegram_transfer_once() {
    for auto in [false, true] {
        let (temp, root) = issue_2832_fixture();
        let content = issue_2832_combined(&root, temp.path(), auto);
        assert_telegram_transfer_section_once(&content);
    }
}

#[test]
fn room_orchestrator_and_member_contexts_include_telegram_transfer_once() {
    for is_coordinator in [false, true] {
        for auto in [false, true] {
            let temp = tempfile::tempdir().expect("tempdir");
            let ac = temp.path().join(".ac");
            let matrix = ac.join("_agent_dev-rust");
            let replica = ac.join("room-1-team").join("__agent_dev-rust");
            std::fs::create_dir_all(&matrix).expect("create matrix");
            std::fs::create_dir_all(&replica).expect("create replica");
            std::fs::write(matrix.join("Role.md"), "ROLE_SENTINEL").expect("write role");
            std::fs::write(
                replica.join("config.json"),
                concat!(
                    r#"{"identity":"../../_agent_dev-rust","context":["#,
                    r#""$AGENTSCOMMANDER_CONTEXT","../../_agent_dev-rust/Role.md"]}"#
                ),
            )
            .expect("write config");
            let path = materialize_agent_context_file_with_filename(
                &path_string(&replica),
                "AGENTS.md",
                &[],
                is_coordinator,
                auto,
                None,
            )
            .expect("materialize")
            .expect("context path");
            let content = std::fs::read_to_string(path).expect("read context");
            assert_telegram_transfer_section_once(&content);
            if auto {
                let transfer = content.find(HEADING).expect("telegram transfer heading");
                let maintenance = content
                    .find("## Self-Maintenance")
                    .expect("self-maintenance heading");
                assert!(transfer < maintenance);
            }
            if is_coordinator {
                let transfer = content.find(HEADING).expect("telegram transfer heading");
                let orchestrator = content
                    .find("# Orchestrator Context")
                    .expect("orchestrator heading");
                assert!(transfer < orchestrator);
            }
        }
    }
}

#[test]
fn direct_matrix_materialized_context_includes_telegram_transfer_once() {
    let temp = tempfile::tempdir().expect("tempdir");
    let ac = temp.path().join(".ac");
    let matrix = ac.join("_agent_dev-rust");
    std::fs::create_dir_all(&matrix).expect("create matrix");
    std::fs::write(matrix.join("Role.md"), "MATRIX_ROLE").expect("write role");
    let path = materialize_agent_context_file_with_filename(
        &path_string(&matrix),
        "AGENTS.md",
        &[],
        false,
        false,
        None,
    )
    .expect("materialize")
    .expect("context path");
    let content = std::fs::read_to_string(path).expect("read context");
    assert_telegram_transfer_section_once(&content);
}

#[test]
fn temp_room_materialized_context_includes_telegram_transfer_once() {
    let room = TempRoomFixture::create(73);
    let path = materialize_agent_context_file_with_filename(
        &path_string(&room.room_dir),
        "AGENTS.md",
        &[],
        false,
        true,
        None,
    )
    .expect("materialize")
    .expect("context path");
    let content = std::fs::read_to_string(path).expect("read context");
    assert_telegram_transfer_section_once(&content);
    assert!(!content.contains("## Self-Maintenance (auto"), "{content}");
}
