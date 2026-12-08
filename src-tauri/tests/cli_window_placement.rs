use cli_test_fixture::{self as cli_binary, spawn_lock, Fixture as Tmp};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn command_for_binary(bin: &Path) -> Command {
    let mut command = Command::new(bin);
    let stem = bin.file_stem().expect("bin stem").to_string_lossy();
    if !stem.contains('_') {
        command.env("AGENTSCOMMANDER_CONFIG_DIR", config_dir_for_bin(bin));
    }
    command
}

fn config_dir_for_bin(bin: &Path) -> PathBuf {
    let stem = bin.file_stem().expect("bin stem").to_string_lossy();
    bin.parent().expect("bin parent").join(format!(".{stem}"))
}

fn run(bin: &Path, args: &[&str]) -> (Option<i32>, String, String) {
    let mut command = command_for_binary(bin);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let child = {
        let _guard = spawn_lock();
        command.spawn().expect("spawn binary")
    };
    let out = child.wait_with_output().expect("collect output");
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

fn run_with_env(bin: &Path, env_value: &str) -> (Option<i32>, String, String) {
    let mut command = command_for_binary(bin);
    command
        .env("AC_TEST_WINDOW_PLACEMENT", env_value)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let child = {
        let _guard = spawn_lock();
        command.spawn().expect("spawn binary")
    };
    let out = child.wait_with_output().expect("collect output");
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn normal_binary_refuses_cli_placement_input() {
    let tmp = Tmp::new("placement-prod-cli");
    let bin = copy_binary_as(tmp.path(), "agentscommander.exe");
    let (code, stdout, stderr) = run(
        &bin,
        &[
            "--app",
            "--window-x",
            "-1",
            "--window-y",
            "0",
            "--window-width",
            "100",
            "--window-height",
            "100",
        ],
    );
    assert_eq!(code, Some(1), "stdout: {stdout}\nstderr: {stderr}");
    assert!(stderr.contains("test_placement_requires_testeable_binary"));
}

#[test]
fn workgroup_binary_refuses_cli_placement_input() {
    let tmp = Tmp::new("placement-wg-cli");
    let bin = copy_binary_as(tmp.path(), "agentscommander_wg1-dev-team.exe");
    let (code, stdout, stderr) = run(
        &bin,
        &[
            "--app",
            "--window-x",
            "-1",
            "--window-y",
            "0",
            "--window-width",
            "100",
            "--window-height",
            "100",
        ],
    );
    assert_eq!(code, Some(1), "stdout: {stdout}\nstderr: {stderr}");
    assert!(stderr.contains("test_placement_requires_testeable_binary"));
}

#[test]
fn normal_binary_refuses_env_placement_input_before_parsing() {
    let tmp = Tmp::new("placement-prod-env");
    let bin = copy_binary_as(tmp.path(), "agentscommander.exe");
    let (code, stdout, stderr) = run_with_env(&bin, "not-json");
    assert_eq!(code, Some(1), "stdout: {stdout}\nstderr: {stderr}");
    assert!(stderr.contains("test_placement_requires_testeable_binary"));
    assert!(!stderr.contains("invalid_AC_TEST_WINDOW_PLACEMENT_json"));
}

#[test]
fn workgroup_binary_refuses_env_placement_input_before_parsing() {
    let tmp = Tmp::new("placement-wg-env");
    let bin = copy_binary_as(tmp.path(), "agentscommander_wg1-dev-team.exe");
    let (code, stdout, stderr) = run_with_env(&bin, "not-json");
    assert_eq!(code, Some(1), "stdout: {stdout}\nstderr: {stderr}");
    assert!(stderr.contains("test_placement_requires_testeable_binary"));
    assert!(!stderr.contains("invalid_AC_TEST_WINDOW_PLACEMENT_json"));
}

#[test]
fn testable_binary_reports_malformed_env() {
    let tmp = Tmp::new("placement-testable-env");
    let bin = copy_binary_as(tmp.path(), "agentscommander_testeable.exe");
    let (code, stdout, stderr) = run_with_env(&bin, "not-json");
    assert_eq!(code, Some(1), "stdout: {stdout}\nstderr: {stderr}");
    assert!(stderr.contains("invalid_AC_TEST_WINDOW_PLACEMENT_json"));
}

#[test]
fn window_maximized_alone_counts_as_testable_only_input() {
    let tmp = Tmp::new("placement-maximized");
    let bin = copy_binary_as(tmp.path(), "agentscommander.exe");
    let (code, stdout, stderr) = run(&bin, &["--app", "--window-maximized"]);
    assert_eq!(code, Some(1), "stdout: {stdout}\nstderr: {stderr}");
    assert!(stderr.contains("test_placement_requires_testeable_binary"));
}

fn copy_binary_as(tmp: &Path, name: &str) -> PathBuf {
    let src = Path::new(env!("CARGO_BIN_EXE_agentscommander"));
    cli_binary::place_binary(src, tmp, name)
}
