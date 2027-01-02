use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

fn workspace_root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("src-tauri has a workspace parent")
}

fn rust_sources(root: &Path) -> Vec<PathBuf> {
    fn visit(directory: &Path, files: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(directory).expect("read source directory") {
            let path = entry.expect("source directory entry").path();
            if path.is_dir() {
                visit(&path, files);
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                files.push(path);
            }
        }
    }

    let mut files = Vec::new();
    visit(root, &mut files);
    files.sort();
    files
}

fn occurrences(body: &str, needle: &str) -> usize {
    body.match_indices(needle).count()
}

/// Collapse every run of ASCII whitespace to a single space, then drop the
/// space in front of `.`, `(` and `,`, so a cosmetic multiline reflow of a
/// constructor call cannot hide a spawn site.
fn normalized(body: &str) -> String {
    body.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .replace(" .", ".")
        .replace(" (", "(")
        .replace(" ,", ",")
}

/// Repo-root-relative, forward-slash key. Unlike `pty_writer_inventory.rs`,
/// this strips the WORKSPACE root, so paths under `crates/` resolve too.
fn relative_of(path: &Path) -> String {
    path.strip_prefix(workspace_root())
        .expect("source is below workspace root")
        .to_string_lossy()
        .replace('\\', "/")
}

/// The `members` of the workspace `Cargo.toml`, derived rather than listed, so
/// a workspace crate added later is scanned without editing this guard.
fn workspace_members() -> Vec<String> {
    let manifest = std::fs::read_to_string(workspace_root().join("Cargo.toml"))
        .expect("read workspace Cargo.toml");
    let mut members = Vec::new();
    let mut inside = false;
    for line in manifest.lines() {
        let line = line.trim();
        if !inside {
            inside = line.starts_with("members = [");
            continue;
        }
        if line.starts_with(']') {
            break;
        }
        let member = line.trim_matches(|c| c == '"' || c == ',' || c == ' ');
        if !member.is_empty() {
            members.push(member.to_string());
        }
    }
    assert!(!members.is_empty(), "parsed no workspace members");
    assert!(
        members.iter().any(|member| member == "src-tauri"),
        "workspace members {members:?} do not include src-tauri"
    );
    for member in &members {
        assert!(
            workspace_root().join(member).join("src").is_dir(),
            "workspace member {member} has no src directory"
        );
    }
    members
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reason {
    /// `process/host/login.rs`: runs the login-shell probe that is the source
    /// of the search path.
    Owner,
    /// Already resolves and executes with `effective_search_path()`.
    CoveredBy2589,
    /// The coding-agent PTY launch, covered by P1's
    /// `apply_search_path_to_pty_command`.
    CoveredByP1,
    /// Runs inside a container, where the image's own PATH governs.
    ContainerInternal,
    /// This site is under `#[cfg(windows)]`; Windows lookup stays unchanged.
    WindowsOnly,
    /// This site is inside `#[cfg(test)]` code.
    TestOnly,
    /// A base-system utility that must not be shadowed by a user bin dir.
    PosixBaseUtility,
    /// An `open::` call handing a path or URL to the desktop handler.
    DesktopOpener,
    /// #4843: probes what the app's own processes (`WebKitGTK`) see, so it keeps
    /// the app's `PATH`.
    AppEnvProbe,
}

use Reason::{
    AppEnvProbe, ContainerInternal, CoveredBy2589, CoveredByP1, DesktopOpener, Owner,
    PosixBaseUtility, TestOnly, WindowsOnly,
};

const REASON_VOCABULARY: &str = "owner, covered-by-2589, covered-by-p1, container-internal, \
windows-only, test-only, posix-base-utility, desktop-opener, app-env-probe \
(precedence in that order, test-only first)";

/// file, total constructor occurrences, covered, and the exempt breakdown.
/// Sum of `covered` plus every reason count MUST equal `total`.
type Row = (&'static str, usize, usize, &'static [(Reason, usize)]);

// Batch #3503: recertified by the workspace source walk after merging main.
// Extracted helpers add no constructor sites; all 99 classified rows still match.
// #4016: recertified by the source walk; cli_stdout/tests.rs adds one TestOnly
// child-runner constructor, for 100 classified rows.
// #4752 P02 adds one TestOnly row, for 101 classified rows.
// #4788 adds two TestOnly rows (lock holder child, wrapper child), for 103
// classified rows.
// #4843 adds one AppEnvProbe site to the process.rs row (gst-inspect-1.0 probe).
// #5174 P02 adds one TestOnly row (test_support.rs `#[cfg(test)]` run_case child).
// #5275 adds one TestOnly row (signal_exit/tests.rs child re-exec).
// #6223 adds two TestOnly rows (cli/send enqueue & commands root_wake child).
const FAKE_SHELL_RS: &str = "src-tauri/src/process/host/login/fake_shell.rs";
const PROFILE_TESTS_RS: &str = "src-tauri/src/config/profile/tests.rs";
const LOCK_TESTS_RS: &str = "src-tauri/src/filesystem/single_instance_lock/tests.rs";
const WEB_ROUTES_TESTS: Row = (
    "src-tauri/src/web/commands/tests/routes.rs",
    1,
    0,
    &[(TestOnly, 1)],
);
const INVENTORY: &[Row] = &[
    (
        "src-tauri/src/commands/web_browser/tests.rs",
        1,
        0,
        &[(TestOnly, 1)],
    ),
    (
        "src-tauri/src/commands/window/main_window_diagnostics/tests.rs",
        1,
        0,
        &[(TestOnly, 1)],
    ),
    ("src-tauri/src/events/pty/tests.rs", 1, 0, &[(TestOnly, 1)]),
    (
        "src-tauri/src/pty/menu_guard/tests.rs",
        1,
        0,
        &[(TestOnly, 1)],
    ),
    (
        "src-tauri/src/phone/mailbox/tests/clear_watch.rs",
        1,
        0,
        &[(TestOnly, 1)],
    ),
    (
        "src-tauri/src/commands/web/tests.rs",
        1,
        0,
        &[(TestOnly, 1)],
    ),
    (
        "src-tauri/src/commands/session/destroy/tests.rs",
        1,
        0,
        &[(TestOnly, 1)],
    ),
    (
        "src-tauri/src/events/session/tests.rs",
        1,
        0,
        &[(TestOnly, 1)],
    ),
    (
        "src-tauri/src/phone/mailbox/tests/test_settle/root_protection.rs",
        1,
        0,
        &[(TestOnly, 1)],
    ),
    (
        "crates/session-bridge/src/bin/agentscommander-api-helper/filesystem/tests.rs",
        1,
        0,
        &[(TestOnly, 1)],
    ),
    (
        "crates/session-bridge/src/lib.rs",
        1,
        0,
        &[(ContainerInternal, 1)],
    ),
    (
        "src-tauri/src/agent_update/tests/pass_end.rs",
        1,
        0,
        &[(TestOnly, 1)],
    ),
    (
        "src-tauri/src/agent_update/tests/update_cancellation.rs",
        4,
        0,
        &[(TestOnly, 4)],
    ),
    (
        "src-tauri/src/process/agent/update.rs",
        2,
        0,
        &[(CoveredBy2589, 2)],
    ),
    (
        "src-tauri/src/process/agent/owner.rs",
        1,
        0,
        &[(CoveredBy2589, 1)],
    ),
    (
        "src-tauri/src/process/agent/owner/command_run.rs",
        1,
        0,
        &[(CoveredBy2589, 1)],
    ),
    (
        "src-tauri/src/process/harness.rs",
        3,
        2,
        &[(WindowsOnly, 1)],
    ),
    ("src-tauri/src/cli_stdout/tests.rs", 1, 0, &[(TestOnly, 1)]),
    ("src-tauri/src/test_support.rs", 1, 0, &[(TestOnly, 1)]),
    (
        "src-tauri/src/app_run/signal_exit/tests.rs",
        1,
        0,
        &[(TestOnly, 1)],
    ),
    (
        "src-tauri/src/cli/tests/startup_message_tests.rs",
        1,
        0,
        &[(TestOnly, 1)],
    ),
    (
        "src-tauri/src/cli/task_ops/tests/issue_2837_recovery.rs",
        1,
        0,
        &[(TestOnly, 1)],
    ),
    (
        "src-tauri/src/commands/ac_discovery/tests/discovery.rs",
        10,
        0,
        &[(TestOnly, 10)],
    ),
    (
        "src-tauri/src/commands/ac_discovery/tests/gitignore_layout.rs",
        9,
        0,
        &[(TestOnly, 9)],
    ),
    (
        "src-tauri/src/commands/ac_discovery/tests/gitignore_rules.rs",
        13,
        0,
        &[(TestOnly, 13)],
    ),
    (
        "src-tauri/src/commands/ac_discovery/tests/snapshot_null.rs",
        1,
        0,
        &[(TestOnly, 1)],
    ),
    (
        "src-tauri/src/commands/config/tests/room_idle_confirmation.rs",
        1,
        0,
        &[(TestOnly, 1)],
    ),
    (
        "src-tauri/src/commands/config/tests/selection_api/bench/drain.rs",
        1,
        0,
        &[(TestOnly, 1)],
    ),
    (
        "src-tauri/src/commands/config/web_remote.rs",
        1,
        0,
        &[(DesktopOpener, 1)],
    ),
    (
        "src-tauri/src/commands/entity_creation/creation_trace/tests.rs",
        2,
        0,
        &[(TestOnly, 2)],
    ),
    (
        "src-tauri/src/commands/entity_creation/tests/stage_e_cross_process.rs",
        1,
        0,
        &[(TestOnly, 1)],
    ),
    (
        "src-tauri/src/commands/entity_creation/tests/team_config.rs",
        1,
        0,
        &[(TestOnly, 1)],
    ),
    (
        "src-tauri/src/commands/entity_creation/tests/workgroup_delete.rs",
        1,
        0,
        &[(TestOnly, 1)],
    ),
    (
        "src-tauri/src/commands/repos/tests.rs",
        1,
        0,
        &[(TestOnly, 1)],
    ),
    (
        "src-tauri/src/commands/session/selection_executor/tests/protected_carrier.rs",
        1,
        0,
        &[(TestOnly, 1)],
    ),
    (
        "src-tauri/src/commands/session/tests/launch_and_probe.rs",
        1,
        0,
        &[(TestOnly, 1)],
    ),
    (
        "src-tauri/src/commands/wg_delete_diagnostic/tests.rs",
        1,
        0,
        &[(TestOnly, 1)],
    ),
    (
        "src-tauri/src/commands/window.rs",
        2,
        0,
        &[(DesktopOpener, 2)],
    ),
    ("src-tauri/src/process/git/cache.rs", 1, 1, &[]),
    (
        "src-tauri/src/config/agent_config/load_probe_harness.rs",
        3,
        0,
        &[(TestOnly, 3)],
    ),
    (
        "src-tauri/src/config/agent_config/tests/pair_fixture.rs",
        1,
        0,
        &[(TestOnly, 1)],
    ),
    (
        "src-tauri/src/config/agent_memory/tests.rs",
        2,
        0,
        &[(TestOnly, 2)],
    ),
    (
        "src-tauri/src/config/entity_creation/teams/sources/tests.rs",
        1,
        0,
        &[(TestOnly, 1)],
    ),
    ("src-tauri/src/process/git/mutation.rs", 4, 4, &[]),
    ("src-tauri/src/process/git/read.rs", 3, 3, &[]),
    (
        "src-tauri/src/process/git/read/tests.rs",
        2,
        0,
        &[(TestOnly, 2)],
    ),
    ("src-tauri/src/process/host/login.rs", 1, 0, &[(Owner, 1)]),
    // #4608: `#[cfg(all(test, unix))]` fake login shell; its executable probe is test-only.
    (FAKE_SHELL_RS, 1, 0, &[(TestOnly, 1)]),
    (
        "src-tauri/src/config/coding_agents_catalog/tests.rs",
        1,
        0,
        &[(TestOnly, 1)],
    ),
    (
        "src-tauri/src/config/coding_agents_catalog/tests/catalog_rename_migration.rs",
        3,
        0,
        &[(TestOnly, 3)],
    ),
    (
        "src-tauri/src/config/coding_agents_catalog/tests/managed_catalog_publication.rs",
        1,
        0,
        &[(TestOnly, 1)],
    ),
    (
        "src-tauri/src/config/config_seed/tests/copy_and_warnings.rs",
        1,
        0,
        &[(TestOnly, 1)],
    ),
    (
        "src-tauri/src/config/agent_path/tests.rs",
        3,
        0,
        &[(TestOnly, 3)],
    ),
    (
        "src-tauri/src/config/daemon_pid/tests.rs",
        1,
        0,
        &[(TestOnly, 1)],
    ),
    (PROFILE_TESTS_RS, 1, 0, &[(TestOnly, 1)]),
    (
        "src-tauri/src/config/environment/tests.rs",
        1,
        0,
        &[(TestOnly, 1)],
    ),
    (
        "src-tauri/src/config/injected_messages/tests/n_cases.rs",
        1,
        0,
        &[(TestOnly, 1)],
    ),
    (
        "src-tauri/src/config/instance_gitignore/tests.rs",
        1,
        0,
        &[(TestOnly, 1)],
    ),
    (
        "src-tauri/src/config/local_config_io/tests.rs",
        1,
        0,
        &[(TestOnly, 1)],
    ),
    (
        "src-tauri/src/config/local_config_io/tests/pair.rs",
        1,
        0,
        &[(TestOnly, 1)],
    ),
    (
        "src-tauri/src/config/loops/tests/issue_2682_lock.rs",
        1,
        0,
        &[(TestOnly, 1)],
    ),
    (
        "src-tauri/src/config/loops/tests/state_rename_migration.rs",
        2,
        0,
        &[(TestOnly, 2)],
    ),
    (
        "src-tauri/src/config/naming_migration/tests.rs",
        1,
        0,
        &[(TestOnly, 1)],
    ),
    (
        "src-tauri/src/config/project_settings/tests/b4a.rs",
        2,
        0,
        &[(TestOnly, 2)],
    ),
    ("src-tauri/src/process/git/context.rs", 1, 1, &[]),
    (
        "src-tauri/src/config/sessions_persistence/tests.rs",
        1,
        0,
        &[(TestOnly, 1)],
    ),
    (
        "src-tauri/src/config/settings/tests/lock_debug_and_id_hash_schema.rs",
        1,
        0,
        &[(TestOnly, 1)],
    ),
    (
        "src-tauri/src/config/settings/tests/project_migration_process.rs",
        1,
        0,
        &[(TestOnly, 1)],
    ),
    (
        "src-tauri/src/config/teams/discovery.rs",
        1,
        0,
        &[(TestOnly, 1)],
    ),
    ("src-tauri/src/filesystem/tests.rs", 1, 0, &[(TestOnly, 1)]),
    (LOCK_TESTS_RS, 1, 0, &[(TestOnly, 1)]),
    (
        "src-tauri/src/filesystem/context_history/tests.rs",
        1,
        0,
        &[(TestOnly, 1)],
    ),
    (
        "src-tauri/src/context_history/store/tests.rs",
        1,
        0,
        &[(TestOnly, 1)],
    ),
    (
        "src-tauri/src/loops/scheduler/tests/issue_2682.rs",
        1,
        0,
        &[(TestOnly, 1)],
    ),
    (
        "src-tauri/src/path_identity/tests/terminal_snapshot.rs",
        1,
        0,
        &[(TestOnly, 1)],
    ),
    (
        "src-tauri/src/phone/mailbox/tests/physical_cwd.rs",
        1,
        0,
        &[(TestOnly, 1)],
    ),
    (
        "src-tauri/src/phone/mailbox/tests/project_refresh.rs",
        1,
        0,
        &[(TestOnly, 1)],
    ),
    (
        "src-tauri/src/phone/mailbox/tests/remote_activity.rs",
        1,
        0,
        &[(TestOnly, 1)],
    ),
    (
        "src-tauri/src/phone/mailbox/tests/retained_exited.rs",
        1,
        0,
        &[(TestOnly, 1)],
    ),
    (
        "src-tauri/src/phone/mailbox/tests/stuck_wake.rs",
        1,
        0,
        &[(TestOnly, 1)],
    ),
    (
        "src-tauri/src/process.rs",
        4,
        1,
        &[(WindowsOnly, 1), (PosixBaseUtility, 1), (AppEnvProbe, 1)],
    ),
    (
        "src-tauri/src/process/host/credentials/tests.rs",
        2,
        0,
        &[(TestOnly, 2)],
    ),
    (
        "src-tauri/src/process/harness/tests.rs",
        3,
        0,
        &[(TestOnly, 3)],
    ),
    ("src-tauri/src/process/tests.rs", 2, 0, &[(TestOnly, 2)]),
    (
        "src-tauri/src/pty/credentials/tests.rs",
        4,
        0,
        &[(TestOnly, 4)],
    ),
    ("src-tauri/src/process/docker/execution.rs", 1, 1, &[]),
    (
        "src-tauri/src/process/git/watcher.rs",
        2,
        1,
        &[(WindowsOnly, 1)],
    ),
    (
        "src-tauri/src/process/git/watcher/tests.rs",
        1,
        0,
        &[(TestOnly, 1)],
    ),
    (
        "src-tauri/src/pty/git_watcher/tests.rs",
        1,
        0,
        &[(TestOnly, 1)],
    ),
    (
        "src-tauri/src/process/host/job/tests.rs",
        2,
        0,
        &[(TestOnly, 2)],
    ),
    (
        "src-tauri/src/pty/local_backend/launch.rs",
        1,
        0,
        &[(CoveredByP1, 1)],
    ),
    (
        "src-tauri/src/pty/local_backend/tests/blocked_writer_teardown.rs",
        1,
        0,
        &[(TestOnly, 1)],
    ),
    (
        "src-tauri/src/pty/local_backend/tests/conpty.rs",
        1,
        0,
        &[(TestOnly, 1)],
    ),
    (
        "src-tauri/src/pty/local_backend/tests/context_gate.rs",
        1,
        0,
        &[(TestOnly, 1)],
    ),
    (
        "src-tauri/src/pty/local_backend/tests/detached_work.rs",
        3,
        0,
        &[(TestOnly, 3)],
    ),
    (
        "src-tauri/src/pty/local_backend/tests/unleash_git_brakes.rs",
        3,
        0,
        &[(TestOnly, 3)],
    ),
    ("src-tauri/src/process/git/remote.rs", 1, 1, &[]),
    ("src-tauri/src/process/github.rs", 1, 1, &[]),
    ("src-tauri/src/process/tailscale.rs", 1, 1, &[]),
    (
        "src-tauri/src/pty/terminal_snapshot/tests/acceptance/daemon_paths.rs",
        1,
        0,
        &[(TestOnly, 1)],
    ),
    (
        "src-tauri/src/pty/terminal_snapshot/tests/acceptance/fixture.rs",
        1,
        0,
        &[(TestOnly, 1)],
    ),
    (
        "src-tauri/src/pty/terminal_snapshot/tests/acceptance/room_targets.rs",
        1,
        0,
        &[(TestOnly, 1)],
    ),
    (
        "src-tauri/src/pty/terminal_snapshot/tests/acceptance/scanner_shutdown.rs",
        1,
        0,
        &[(TestOnly, 1)],
    ),
    (
        "src-tauri/src/pty/terminal_snapshot/tests/acceptance/window_screenshot_router.rs",
        1,
        0,
        &[(TestOnly, 1)],
    ),
    (
        "src-tauri/src/pty/terminal_snapshot/tests/p44_denial.rs",
        1,
        0,
        &[(TestOnly, 1)],
    ),
    (
        "src-tauri/src/pty/terminal_snapshot/tests/resource.rs",
        1,
        0,
        &[(TestOnly, 1)],
    ),
    (
        "src-tauri/src/resource_monitor/windows/platform/tests.rs",
        1,
        0,
        &[(TestOnly, 1)],
    ),
    (
        "src-tauri/src/session/context_alerts/tests/resolution.rs",
        1,
        0,
        &[(TestOnly, 1)],
    ),
    (
        "src-tauri/src/session/remote_alerts/tests.rs",
        1,
        0,
        &[(TestOnly, 1)],
    ),
    (
        "src-tauri/src/session/selection/tests/response_registration.rs",
        1,
        0,
        &[(TestOnly, 1)],
    ),
    (
        "src-tauri/src/testability/ui_automation/tests/pid.rs",
        2,
        0,
        &[(TestOnly, 2)],
    ),
    (
        "src-tauri/src/tests/startup/issue_1930_linux.rs",
        1,
        0,
        &[(TestOnly, 1)],
    ),
    (
        "src-tauri/src/web/commands/tests/room_idle.rs",
        1,
        0,
        &[(TestOnly, 1)],
    ),
    (
        "src-tauri/src/cli/send/tests/enqueue.rs",
        2,
        0,
        &[(TestOnly, 2)],
    ),
    (
        "src-tauri/src/commands/phone/mailbox/tests/root_wake.rs",
        1,
        0,
        &[(TestOnly, 1)],
    ),
    WEB_ROUTES_TESTS,
];

const NEEDLES: &[&str] = &[
    concat!("Command", "::new("),
    concat!("CommandBuilder", "::new("),
    concat!("open::", "that("),
    concat!("open::", "that_detached("),
    concat!("open::", "with("),
    concat!("open::", "with_detached("),
    concat!("open::", "commands("),
    concat!("open::", "with_command("),
    concat!("open::", "that_in_background("),
    concat!("open::", "with_in_background("),
];

fn constructor_count(body: &str) -> usize {
    NEEDLES.iter().map(|needle| occurrences(body, needle)).sum()
}

/// Every production point where `AgentsCommander` executes something either
/// applies the #2589 effective search path or is classified exempt with one
/// reason from a fixed vocabulary. For each scanned file the guard checks
/// `total == covered + sum(exempt)`, so an added or removed site anywhere,
/// covered or not, reddens it until a human classifies the site.
///
/// What this guard still cannot see:
///
/// - It cannot tell a production site from a test site; it relies on a human
///   classification and only notices that the COUNT moved. So it cannot catch
///   converting an existing test site into a production one in place, which
///   leaves the total unchanged.
/// - It sees only the `src/` directory of each workspace member. A spawn from
///   `src-tauri/build.rs`, from any `tests/` directory, from a vendored or
///   non-member directory, or through an external crate that spawns internally
///   (as `open` does) is invisible unless its call needle is in `NEEDLES`.
/// - It is a text scan. A command built through a macro, an alias
///   (`use std::process::Command as Proc;`) or a helper returning a `Command`
///   is not matched.
#[test]
fn every_production_spawn_site_is_covered_or_classified() {
    // Needle self-check: a longer identifier ending in `Command(` is not a site.
    for identifier in ["build_agent_spawn_command(", "resolve_agent_spawn_command("] {
        assert_eq!(
            constructor_count(identifier),
            0,
            "{identifier} matched a needle"
        );
    }

    let members = workspace_members();
    let mut scanned = std::collections::BTreeMap::new();
    for member in &members {
        for path in rust_sources(&workspace_root().join(member).join("src")) {
            let body = normalized(&std::fs::read_to_string(&path).expect("read source"));
            let total = constructor_count(&body);
            if total > 0 {
                scanned.insert(relative_of(&path), body);
            }
        }
    }

    // 1. Set equality.
    let scanned_keys: BTreeSet<&str> = scanned.keys().map(String::as_str).collect();
    let inventory_keys: BTreeSet<&str> = INVENTORY.iter().map(|row| row.0).collect();
    assert_eq!(
        INVENTORY.len(),
        inventory_keys.len(),
        "duplicate INVENTORY row"
    );
    let unlisted: Vec<String> = scanned_keys
        .difference(&inventory_keys)
        .map(|file| format!("{file} (total {})", constructor_count(&scanned[*file])))
        .collect();
    let stale: Vec<&&str> = inventory_keys.difference(&scanned_keys).collect();
    assert!(
        unlisted.is_empty() && stale.is_empty(),
        "spawn census out of date.\nunlisted files (open each, classify every site, add a row):\
         \n  {}\n\
         listed files with no constructor left: {stale:?}\nreasons: {REASON_VOCABULARY}",
        unlisted.join("\n  ")
    );

    // 2. Arithmetic identity, per file.
    for (file, total, covered, exempt) in INVENTORY {
        let declared = covered + exempt.iter().map(|(_, count)| count).sum::<usize>();
        assert_eq!(declared, *total, "{file}: row does not sum to its total");
        let measured = constructor_count(&scanned[*file]);
        assert_eq!(
            measured, *total,
            "{file}: constructor total moved from {total} to {measured}. Open the file, classify \
             the new site as covered or one of: {REASON_VOCABULARY}; then update its row"
        );
    }

    // 3. Decorator count, with no exclusion list.
    for (file, _, covered, _) in INVENTORY.iter().filter(|row| row.2 > 0) {
        let decorators = occurrences(&scanned[*file], concat!("apply_search_path", "_to_"));
        assert_eq!(decorators, *covered, "{file}: decorator count != covered");
    }
    // The P1 site's `CommandBuilder` is built in `local_backend/launch.rs`; the
    // P1 statement that decorates it runs in `local_backend.rs`.
    let p1_file = "src-tauri/src/pty/local_backend/launch.rs";
    let p1_row = INVENTORY
        .iter()
        .find(|row| row.0 == p1_file)
        .expect("local_backend/launch.rs row");
    assert_eq!(p1_row.2, 0, "{p1_file} must stay covered 0");
    assert_eq!(
        p1_row
            .3
            .iter()
            .filter(|(reason, _)| *reason == CoveredByP1)
            .map(|(_, n)| n)
            .sum::<usize>(),
        1,
        "{p1_file} must carry exactly one covered-by-p1 site"
    );

    // 4. P1 anti-revert: the full production statement, exactly once.
    let p1_statement = concat!(
        "crate::config::agent_path::",
        "apply_search_path_to_pty_command",
        "(&mut command);"
    );
    let p1_statement_body = normalized(
        &std::fs::read_to_string(workspace_root().join("src-tauri/src/pty/local_backend.rs"))
            .expect("read local_backend.rs"),
    );
    assert_eq!(
        occurrences(&p1_statement_body, p1_statement),
        1,
        "P1 statement"
    );

    // 5. Non-vacuity, including scope.
    assert!(!scanned.is_empty(), "scanned no spawn sites");
    assert!(INVENTORY.iter().any(|row| row.2 > 0), "no covered row");
    assert!(
        INVENTORY.iter().any(|row| !row.3.is_empty()),
        "no exempt row"
    );
    assert!(members.len() > 1, "only one scan root derived");
    assert!(
        scanned.keys().any(|key| key.starts_with("crates/")),
        "no crates/ key"
    );
}
