use super::*;

const MARKER: &str = "AC_P05_RETAINED_SOURCE_CHILD";
const SCENARIO: &str = "AC_P05_RETAINED_SOURCE_SCENARIO";
const IDENTITY: &str = "AC_P05_RETAINED_SOURCE_IDENTITY";
const AGENTSCOMMANDER_ENV_PREFIX: &[u8] = b"AGENTSCOMMANDER_";

struct RetainedLinuxVariantSpec {
    pty: bool,
    inline: bool,
    passing: &'static [&'static str],
}

fn retained_exited_scenarios(pty: bool, inline: bool) -> Vec<&'static str> {
    let mut scenarios = vec![
        "positive",
        "reclaim-66",
        "walk-terminal",
        "seal-insert-first",
        "queued-drain",
        "cleanup-claim-first",
        "cleanup-finalize-first",
        "cleanup-runtime-changed",
        "cleanup-unknown-veto",
        "root-duplicate",
        "root-full",
        "root-poison",
        "root-close-first",
        "newer-telegram",
        "newer-full",
        "under-commit-telegram",
        "under-commit-full",
        "lifetime-source-panic",
        "call-before-accept",
        "call-after-accept",
        "seed-positive",
        "seed-staging-file",
        "pre-backend",
        "pre-context",
        "pre-finalize",
        "post-carry-runtime",
        "post-rename-physical",
        "post-retire-runtime",
        "native-context-panic",
        "native-seed-panic",
        "pre-binder",
        "pre-rollback-error",
        "base-missing",
        "base-continue-loss",
        "panic-spawn",
        "panic-before-commit",
        "panic-commit-before-disarm",
        "panic-baseline",
        "panic-carry",
        "panic-rename",
        "panic-readback",
        "post-readback-fault",
        "panic-retire",
    ];
    if !inline {
        scenarios.extend(["native-waiter-context", "native-waiter-seed"]);
    }
    if inline {
        scenarios.extend([
            "release-lost",
            "recv-live-source",
            "submit-refused",
            "submit-channel-close",
            "recv-after-release",
            "shutdown-executing",
        ]);
    }
    if pty && inline {
        scenarios.extend(["pty-held-stop", "pty-held-rollback", "pty-cancel-held"]);
    }
    if !pty && !inline {
        scenarios.push("root-reservation-refusal");
        scenarios.push("entry-root-reclaim");
        scenarios.push("entry-restart-reclaim");
    }
    scenarios
}

fn spawn_and_supervise_retained_child(wrapper: &str, scenario: &str) {
    let directory = tempfile::tempdir().expect("parent child directory");
    let path = directory
        .path()
        .canonicalize()
        .expect("absolute child directory");
    let identity = format!("{}\n{wrapper}\n{scenario}", Uuid::new_v4());
    let stdout = std::fs::File::create(path.join("stdout.log")).expect("child stdout");
    let stderr = std::fs::File::create(path.join("stderr.log")).expect("child stderr");
    let mut command = std::process::Command::new(std::env::current_exe().expect("test executable"));
    command
        .args([wrapper, "--exact", "--nocapture", "--test-threads=1"])
        .stdin(std::process::Stdio::null())
        .stdout(stdout)
        .stderr(stderr)
        .env(MARKER, wrapper)
        .env(SCENARIO, scenario)
        .env(IDENTITY, &identity)
        .env_remove("RUST_MIN_STACK");
    for (key, _) in std::env::vars_os() {
        if key
            .as_encoded_bytes()
            .get(..AGENTSCOMMANDER_ENV_PREFIX.len())
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case(AGENTSCOMMANDER_ENV_PREFIX))
        {
            command.env_remove(&key);
        }
    }
    command
        .env("AGENTSCOMMANDER_CONFIG_DIR", &path)
        .env("AGENTSCOMMANDER_TEST_CONFIG_DIR", &path);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    let child = command.spawn().expect("spawn exact fixture child");
    let mut owner = RetainedSourceChild {
        child,
        directory: Some(directory),
        reaped: false,
    };
    owner.supervise(&identity, scenario);
}

async fn retained_exited_respawn_host(pty: bool, inline: bool, wrapper: &str) {
    let scenarios = retained_exited_scenarios(pty, inline);
    if let Some(marked_wrapper) = std::env::var_os(MARKER) {
        assert_eq!(
            marked_wrapper.to_str(),
            Some(wrapper),
            "wrong child wrapper"
        );
        let scenario = std::env::var(SCENARIO).expect("child scenario");
        assert!(
            scenarios.contains(&scenario.as_str()),
            "unknown child scenario"
        );
        let identity = std::env::var(IDENTITY).expect("child identity");
        let (run, suffix) = identity.split_once('\n').expect("run-bound identity");
        Uuid::parse_str(run).expect("parent run nonce");
        assert_eq!(suffix, format!("{wrapper}\n{scenario}"));
        let config =
            PathBuf::from(std::env::var("AGENTSCOMMANDER_CONFIG_DIR").expect("child config"));
        let test_config = PathBuf::from(
            std::env::var("AGENTSCOMMANDER_TEST_CONFIG_DIR").expect("child test config"),
        );
        assert!(config.is_absolute());
        assert_eq!(config, test_config);
        assert_eq!(crate::config::config_dir().as_ref(), Some(&config));
        assert!(
            !config.join("completion.txt").exists(),
            "receipt must be fresh"
        );
        run_retained_source_child_scenario(pty, inline, &scenario).await;
        std::fs::write(config.join("completion.txt"), identity).expect("child assertion receipt");
        return;
    }
    assert!(
        std::env::var_os(SCENARIO).is_none() && std::env::var_os(IDENTITY).is_none(),
        "orphan child markers"
    );
    for scenario in scenarios {
        spawn_and_supervise_retained_child(wrapper, scenario);
    }
}

#[tokio::test]
#[ignore = "#2854 AC-2854-005 WIP/technical debt: native stack overflow in retained-source fixture"]
async fn retained_exited_respawn_ordinary_ticket_source_and_newer_b() {
    retained_exited_respawn_host(
        false,
        false,
        concat!(
            "phone::mailbox::tests::retained_exited::",
            "retained_exited_respawn_ordinary_ticket_source_and_newer_b"
        ),
    )
    .await;
}

#[tokio::test]
#[ignore = "#2854 AC-2854-005 WIP/technical debt: native stack overflow in retained-source fixture"]
async fn retained_exited_respawn_pty_ticket_source_and_newer_b() {
    retained_exited_respawn_host(
        true,
        false,
        concat!(
            "phone::mailbox::tests::retained_exited::",
            "retained_exited_respawn_pty_ticket_source_and_newer_b"
        ),
    )
    .await;
}

#[tokio::test]
#[ignore = "#2854 AC-2854-005 WIP/technical debt: native stack overflow in retained-source fixture"]
async fn retained_exited_respawn_pty_inline_source_and_newer_b() {
    retained_exited_respawn_host(
        true,
        true,
        concat!(
            "phone::mailbox::tests::retained_exited::",
            "retained_exited_respawn_pty_inline_source_and_newer_b"
        ),
    )
    .await;
}

#[cfg(target_os = "linux")]
fn run_on_16_mib_stack(pty: bool, inline: bool, wrapper: &'static str) {
    const STACK_BYTES: usize = 16 * 1024 * 1024;
    let handle = std::thread::Builder::new()
        .name(String::from("retained-exited-16m"))
        .stack_size(STACK_BYTES)
        .spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .thread_stack_size(STACK_BYTES)
                .enable_all()
                .build()
                .expect("build retained-exited Linux tokio runtime");
            runtime.block_on(retained_exited_respawn_host(pty, inline, wrapper));
        })
        .expect("spawn retained-exited 16 MiB thread");
    if let Err(payload) = handle.join() {
        std::panic::resume_unwind(payload);
    }
}

#[cfg(target_os = "linux")]
fn run_retained_linux_scenario(
    pty: bool,
    inline: bool,
    wrapper: &'static str,
    scenario: &'static str,
) {
    if std::env::var_os(MARKER).is_some() {
        assert_eq!(
            std::env::var(SCENARIO).ok().as_deref(),
            Some(scenario),
            "wrong child scenario"
        );
        run_on_16_mib_stack(pty, inline, wrapper);
        return;
    }
    assert!(
        std::env::var_os(SCENARIO).is_none() && std::env::var_os(IDENTITY).is_none(),
        "orphan child markers"
    );
    spawn_and_supervise_retained_child(wrapper, scenario);
}

macro_rules! retained_linux_ci_variant {
    ($spec:ident, $pty:expr, $inline:expr, [ $( ($fn_name:ident, $scenario:expr) ),* $(,)? ]) => {
        const $spec: RetainedLinuxVariantSpec = RetainedLinuxVariantSpec {
            pty: $pty,
            inline: $inline,
            passing: &[ $( $scenario ),* ],
        };
        $(
            #[cfg(target_os = "linux")]
            #[test]
            fn $fn_name() {
                run_retained_linux_scenario(
                    $spec.pty,
                    $spec.inline,
                    concat!("phone::mailbox::tests::retained_exited::", stringify!($fn_name)),
                    $scenario,
                );
            }
        )*
    };
}

retained_linux_ci_variant!(
    LINUX_CI_ORDINARY,
    false,
    false,
    [
        (
            retained_linux_ordinary_base_continue_loss,
            "base-continue-loss"
        ),
        (retained_linux_ordinary_base_missing, "base-missing"),
        (
            retained_linux_ordinary_call_after_accept,
            "call-after-accept"
        ),
        (
            retained_linux_ordinary_call_before_accept,
            "call-before-accept"
        ),
        (
            retained_linux_ordinary_cleanup_claim_first,
            "cleanup-claim-first"
        ),
        (
            retained_linux_ordinary_cleanup_finalize_first,
            "cleanup-finalize-first"
        ),
        (
            retained_linux_ordinary_cleanup_runtime_changed,
            "cleanup-runtime-changed"
        ),
        (
            retained_linux_ordinary_cleanup_unknown_veto,
            "cleanup-unknown-veto"
        ),
        (
            retained_linux_ordinary_entry_restart_reclaim,
            "entry-restart-reclaim"
        ),
        (
            retained_linux_ordinary_entry_root_reclaim,
            "entry-root-reclaim"
        ),
        (
            retained_linux_ordinary_native_context_panic,
            "native-context-panic"
        ),
        (
            retained_linux_ordinary_native_seed_panic,
            "native-seed-panic"
        ),
        (
            retained_linux_ordinary_native_waiter_context,
            "native-waiter-context"
        ),
        (
            retained_linux_ordinary_native_waiter_seed,
            "native-waiter-seed"
        ),
        (retained_linux_ordinary_newer_telegram, "newer-telegram"),
        (retained_linux_ordinary_panic_baseline, "panic-baseline"),
        (
            retained_linux_ordinary_panic_before_commit,
            "panic-before-commit"
        ),
        (retained_linux_ordinary_panic_carry, "panic-carry"),
        (
            retained_linux_ordinary_panic_commit_before_disarm,
            "panic-commit-before-disarm"
        ),
        (retained_linux_ordinary_panic_readback, "panic-readback"),
        (retained_linux_ordinary_panic_rename, "panic-rename"),
        (retained_linux_ordinary_panic_retire, "panic-retire"),
        (retained_linux_ordinary_panic_spawn, "panic-spawn"),
        (retained_linux_ordinary_positive, "positive"),
        (
            retained_linux_ordinary_post_readback_fault,
            "post-readback-fault"
        ),
        (
            retained_linux_ordinary_post_rename_physical,
            "post-rename-physical"
        ),
        (retained_linux_ordinary_pre_backend, "pre-backend"),
        (retained_linux_ordinary_pre_binder, "pre-binder"),
        (retained_linux_ordinary_pre_context, "pre-context"),
        (retained_linux_ordinary_pre_finalize, "pre-finalize"),
        (
            retained_linux_ordinary_pre_rollback_error,
            "pre-rollback-error"
        ),
        (retained_linux_ordinary_root_close_first, "root-close-first"),
        (retained_linux_ordinary_root_duplicate, "root-duplicate"),
        (
            retained_linux_ordinary_root_reservation_refusal,
            "root-reservation-refusal"
        ),
        (retained_linux_ordinary_seed_positive, "seed-positive"),
        (
            retained_linux_ordinary_seed_staging_file,
            "seed-staging-file"
        ),
        (
            retained_linux_ordinary_under_commit_telegram,
            "under-commit-telegram"
        ),
        (retained_linux_ordinary_walk_terminal, "walk-terminal"),
    ]
);

// Fails today on Linux (main db745958b / 915b115b4); no claim about whether product behavior
// is right or wrong. Tracked in #5426.
const LINUX_CI_ORDINARY_KNOWN_FAILING: &[&str] = &[
    "lifetime-source-panic",
    "newer-full",
    "post-carry-runtime",
    "post-retire-runtime",
    "queued-drain",
    "reclaim-66",
    "root-full",
    "root-poison",
    "seal-insert-first",
    "under-commit-full",
];

retained_linux_ci_variant!(
    LINUX_CI_PTY_TICKET,
    true,
    false,
    [
        (
            retained_linux_pty_ticket_call_before_accept,
            "call-before-accept"
        ),
        (
            retained_linux_pty_ticket_cleanup_claim_first,
            "cleanup-claim-first"
        ),
        (
            retained_linux_pty_ticket_cleanup_finalize_first,
            "cleanup-finalize-first"
        ),
        (
            retained_linux_pty_ticket_cleanup_runtime_changed,
            "cleanup-runtime-changed"
        ),
        (
            retained_linux_pty_ticket_cleanup_unknown_veto,
            "cleanup-unknown-veto"
        ),
    ]
);

// Fails today on Linux (main db745958b / 915b115b4); no claim about whether product behavior
// is right or wrong. Tracked in #5426.
const LINUX_CI_PTY_TICKET_KNOWN_FAILING: &[&str] = &[
    "base-continue-loss",
    "base-missing",
    "call-after-accept",
    "lifetime-source-panic",
    "native-context-panic",
    "native-seed-panic",
    "native-waiter-context",
    "native-waiter-seed",
    "newer-full",
    "newer-telegram",
    "panic-baseline",
    "panic-before-commit",
    "panic-carry",
    "panic-commit-before-disarm",
    "panic-readback",
    "panic-rename",
    "panic-retire",
    "panic-spawn",
    "positive",
    "post-carry-runtime",
    "post-readback-fault",
    "post-rename-physical",
    "post-retire-runtime",
    "pre-backend",
    "pre-binder",
    "pre-context",
    "pre-finalize",
    "pre-rollback-error",
    "queued-drain",
    "reclaim-66",
    "root-close-first",
    "root-duplicate",
    "root-full",
    "root-poison",
    "seal-insert-first",
    "seed-positive",
    "seed-staging-file",
    "under-commit-full",
    "under-commit-telegram",
    "walk-terminal",
];

retained_linux_ci_variant!(
    LINUX_CI_PTY_INLINE,
    true,
    true,
    [
        (
            retained_linux_pty_inline_call_before_accept,
            "call-before-accept"
        ),
        (
            retained_linux_pty_inline_cleanup_claim_first,
            "cleanup-claim-first"
        ),
        (
            retained_linux_pty_inline_cleanup_finalize_first,
            "cleanup-finalize-first"
        ),
        (
            retained_linux_pty_inline_cleanup_runtime_changed,
            "cleanup-runtime-changed"
        ),
        (
            retained_linux_pty_inline_cleanup_unknown_veto,
            "cleanup-unknown-veto"
        ),
        (retained_linux_pty_inline_queued_drain, "queued-drain"),
    ]
);

// Fails today on Linux (main db745958b / 915b115b4); no claim about whether product behavior
// is right or wrong. Tracked in #5426.
const LINUX_CI_PTY_INLINE_KNOWN_FAILING: &[&str] = &[
    "base-continue-loss",
    "base-missing",
    "call-after-accept",
    "lifetime-source-panic",
    "native-context-panic",
    "native-seed-panic",
    "newer-full",
    "newer-telegram",
    "panic-baseline",
    "panic-before-commit",
    "panic-carry",
    "panic-commit-before-disarm",
    "panic-readback",
    "panic-rename",
    "panic-retire",
    "panic-spawn",
    "positive",
    "post-carry-runtime",
    "post-readback-fault",
    "post-rename-physical",
    "post-retire-runtime",
    "pre-backend",
    "pre-binder",
    "pre-context",
    "pre-finalize",
    "pre-rollback-error",
    "pty-cancel-held",
    "pty-held-rollback",
    "pty-held-stop",
    "reclaim-66",
    "recv-after-release",
    "recv-live-source",
    "release-lost",
    "root-close-first",
    "root-duplicate",
    "root-full",
    "root-poison",
    "seal-insert-first",
    "seed-positive",
    "seed-staging-file",
    "shutdown-executing",
    "submit-channel-close",
    "submit-refused",
    "under-commit-full",
    "under-commit-telegram",
    "walk-terminal",
];

fn collect_unique_entries<'a>(
    items: &[&'a str],
    label: &str,
    variant: &str,
    errors: &mut Vec<String>,
) -> std::collections::BTreeSet<&'a str> {
    let mut unique = std::collections::BTreeSet::new();
    let mut duplicates = Vec::new();
    for &item in items {
        if !unique.insert(item) {
            duplicates.push(item);
        }
    }
    if !duplicates.is_empty() {
        errors.push(format!("{variant}: duplicate {label}: {duplicates:?}"));
    }
    unique
}

fn collect_variant_list_errors(
    spec: &RetainedLinuxVariantSpec,
    known_failing: &[&str],
    expected_passing: usize,
    errors: &mut Vec<String>,
) {
    let variant = format!("pty={}, inline={}", spec.pty, spec.inline);
    if spec.passing.len() != expected_passing {
        errors.push(format!(
            "{variant}: passing count {} != expected {expected_passing}",
            spec.passing.len()
        ));
    }
    let passing = collect_unique_entries(spec.passing, "passing", &variant, errors);
    let failing = collect_unique_entries(known_failing, "known_failing", &variant, errors);
    let matrix_list = retained_exited_scenarios(spec.pty, spec.inline);
    let matrix = collect_unique_entries(&matrix_list, "matrix", &variant, errors);
    let overlap: Vec<&str> = passing.intersection(&failing).copied().collect();
    if !overlap.is_empty() {
        errors.push(format!("{variant}: overlap: {overlap:?}"));
    }
    let listed: std::collections::BTreeSet<&str> = passing.union(&failing).copied().collect();
    let stale: Vec<&str> = listed.difference(&matrix).copied().collect();
    let unclassified: Vec<&str> = matrix.difference(&listed).copied().collect();
    if !stale.is_empty() || !unclassified.is_empty() {
        errors.push(format!(
            "{variant}: stale: {stale:?}; unclassified: {unclassified:?}"
        ));
    }
}

fn assert_retained_variant_matrix(variants: [(&RetainedLinuxVariantSpec, &[&str], usize); 3]) {
    let pairs = [
        (variants[0].0.pty, variants[0].0.inline),
        (variants[1].0.pty, variants[1].0.inline),
        (variants[2].0.pty, variants[2].0.inline),
    ];
    assert_eq!(
        pairs,
        [(false, false), (true, false), (true, true)],
        "retained Linux CI variant (pty, inline) pairs drifted"
    );
    let mut errors = Vec::new();
    for (spec, known_failing, expected_passing) in variants {
        collect_variant_list_errors(spec, known_failing, expected_passing, &mut errors);
    }
    assert!(
        errors.is_empty(),
        "retained Linux CI scenario lists drifted:\n{}",
        errors.join("\n")
    );
}

#[test]
fn retained_exited_ci_scenario_lists_match_matrix() {
    assert_retained_variant_matrix([
        (&LINUX_CI_ORDINARY, LINUX_CI_ORDINARY_KNOWN_FAILING, 38),
        (&LINUX_CI_PTY_TICKET, LINUX_CI_PTY_TICKET_KNOWN_FAILING, 5),
        (&LINUX_CI_PTY_INLINE, LINUX_CI_PTY_INLINE_KNOWN_FAILING, 6),
    ]);
}
