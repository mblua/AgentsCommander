# AgentsCommander Regression Testing

This directory contains repeatable, versioned regression suites for AgentsCommander. The suites are written for human-style GUI and CLI validation: each case describes the setup, action sequence, expected result, required evidence, and pass/fail criteria.

The goal is to make future rounds reproducible without turning every run into one large ad hoc report. Each functional area has its own file and should be executed in order unless a case explicitly states that it is independent.

## Regression Map Objective

This directory is the product regression map for acceptance testing. Every user-facing feature, button, option, menu item, dialog action, and persistence expectation should have either a documented case or an explicit planned gap. When a code change touches a UI surface or workflow, scope audit must map the changed files and selectors to the relevant documented cases before deciding what to rerun.

## Visual Test Environment

- The app under test should be `agentscommander_testeable.exe` for deterministic GUI regression runs.
- The testable app uses a disposable config directory next to the binary: `.agentscommander_testeable`.
- The target window title for the testable app is `AC [TESTEABLE]`.
- If multiple AgentsCommander windows are open, never assume the active window is the target. Select the window whose title matches the room under test.
- For GUI and human-style checks, launch the app at the monitor rectangle designated by the user for visual validation.
- Current visual-test baseline:
  - Logical display: `\\.\DISPLAY9`
  - Physical rect for `window-info` / DWM: `Left=-1920 Top=0 Width=1920 Height=1080`
  - Logical rect observed via Windows Forms: `Left=-1920 Top=0 Width=1280 Height=720`
  - Physical and logical rectangles can differ because DPI scaling changes the coordinate space reported by different Windows APIs.
- Before each execution, record the target HWND/PID, process path, window rectangle, whether the window is maximized, and the capture method used.
- In multi-monitor setups, modals and menus can appear outside the crop for the target monitor. Use virtual desktop capture, HWND capture, adjacent crop, or relative-window coordinate capture as fallback evidence.
- If the user assigns a monitor and confirms they will not touch it during the run, treat that monitor as reserved after the launch/placement/maximized gate passes. Recheck placement after relaunches or visible anomalies, but do not spend the run repeatedly proving foreground/process ownership for every screenshot.
- If the monitor is not reserved, or the image visibly shows another window, verify the target window is foreground and unobscured before counting the image as product evidence. Foreground terminals or other windows can contaminate otherwise correct target-rectangle captures.
- Prefer coordinates relative to the detected target window. Do not hardcode absolute screen coordinates except when documenting a concrete execution.

## Deterministic Testable App

Production Windows builds create a raw testable executable alongside the normal production executable:

```text
target/release/agentscommander.exe
target/release/agentscommander_testeable.exe
```

Launch with explicit virtual-desktop placement in physical pixels:

```powershell
.\agentscommander_testeable.exe --app `
  --window-x <x> `
  --window-y <y> `
  --window-width <w> `
  --window-height <h> `
  --window-maximized
```

Current default visual-test example:

```powershell
.\agentscommander_testeable.exe --app `
  --window-x -1920 `
  --window-y 0 `
  --window-width 1920 `
  --window-height 1080 `
  --window-maximized
```

The same placement can be provided through `AC_TEST_WINDOW_PLACEMENT`:

```powershell
$env:AC_TEST_WINDOW_PLACEMENT='{"x":-1920,"y":0,"width":1920,"height":1080,"maximized":true}'
.\agentscommander_testeable.exe --app
```

Placement flags and `AC_TEST_WINDOW_PLACEMENT` are accepted only by `agentscommander_testeable.exe`. Normal, stage, and room binaries fail closed when they receive test placement input.

After launch, query the target window from a separate process:

```powershell
.\agentscommander_testeable.exe window-info
```

`window-info` returns JSON containing `processPath`, PID, HWND, rectangle, and maximized state. Tests must assert that `processPath` exactly equals the launched `agentscommander_testeable.exe` path before clicking or capturing. A passing visual gate should also assert that `window-info` reports approximately `left=-1920`, `top=0`, `width=1920`, `height=1080`, and `maximized:true`. If the user moves the app to a different monitor, update this baseline after measuring the new target with `window-info`.

Historical reference: the old placement `--window-x -2891 --window-y -11 --window-width 1942 --window-height 1102` is obsolete and should not be used as a live visual-test baseline.

## Semantic UI Automation

When the testable GUI is launched with `--ui-automation`, prefer semantic `ui-*` commands over coordinate clicks for WebView controls. Stable targets use exact `data-ac-testid` selectors; screenshots remain evidence, not the action mechanism.

The selector seed and missing-affordance tracker lives in [semantic-ui-automation-affordance-matrix.md](semantic-ui-automation-affordance-matrix.md). If acceptance can perform a behavior with screen and mouse but cannot inspect or operate it semantically, report the missing selector/action there.

## Control Coverage Discipline

Before a GUI suite can be considered complete for a surface, it must inventory the visible controls a user can reasonably press and map them to cases: primary path, alternate choices, cancel/skip, invalid input, save/cancel, and persistence after restart where applicable. Mutually exclusive first-run choices need separate clean-state slices instead of being collapsed into a single happy path.

If a run is intentionally narrower than the full inventory, the report must say so and list the uncovered controls as follow-up coverage. A PASS for a targeted slice is not a PASS for the whole surface.

## Test Reset

Use the explicit reset command only from `agentscommander_testeable.exe` and only when the testable GUI is not running:

```powershell
.\agentscommander_testeable.exe test-reset --confirm-testeable
```

The command deletes only these sibling paths under the executable directory:

- `.agentscommander_testeable`
- `agentscommander_testeable`

It refuses files, symlinks, junctions, mount points, Windows reparse-point directories, normal binaries, and active testable GUI instances. Refusal cases return structured JSON on stderr. Successful runs print newline-delimited JSON on stdout, with a planned-delete record followed by the final result.

## Known Limitation: Root Agent Hook Error

If Claude Code in the testable Root Agent (`.agentscommander_testeable/ac-root-agent`) shows this `PreToolUse:Bash` hook error, record it and reference [#5292](https://github.com/mblua/AgentsCommander/issues/5292):

```text
require is not defined in ES module scope
```

If the commands still run, this error alone is not a failure of the tested feature. In the [#5287](https://github.com/mblua/AgentsCommander/issues/5287) run, it showed on every shell command and the commands still ran.

Confirmed by reproduction (Node v26.12.0): Node raises this error when both conditions hold.

- The Root Agent's `.claude` folder has a CommonJS `.js` hook.
- The nearest `package.json` above the hook has `"type": "module"`. This repository's does, and `target/release/.agentscommander_testeable` is below it.

Confirmed in code: when the checkout is inside a project's `.ac`, `<workspace>/.ac/default.claude` is a [config seed](../features/config-seed.md) source for the testable Root Agent, so a hook can reach its `.claude` folder.

Inferred, not observed: this copy happened in the #5287 run. The test reset deleted the Root Agent folder before anyone checked it. [#5300](https://github.com/mblua/AgentsCommander/issues/5300) tracks this seed inheritance.

This is a known limitation of the testable layout. The cause depends on the two conditions, so do not assume that an installed app is unaffected.

## Case IDs

Use a three-letter functional prefix followed by a zero-padded number:

- `PRJ-###`: Project lifecycle.
- `OCA-###`: Onboarding and coding-agent configuration.
- `AGT-###`: Agent lifecycle.
- `TPL-###`: Agent templates and agency setup.
- `TRM-###`: Terminal sessions.
- `MSG-###`: Inter-agent messaging.
- `WGP-###`: Rooms and peers.
- `SET-###`: Settings and persistence.
- `WIN-###`: Windowing and multi-monitor behavior.
- `E2E-###`: Cross-surface user journeys that stitch multiple suites together.

Cases should become progressively more complex inside each file. If a case depends on an earlier case, state the dependency in the preconditions.

## Evidence Rules

Evidence should be enough for another tester to verify the observed state without rerunning the case immediately.

- Store screenshots, JSON state snapshots, command logs, and notes in the executing tester's allowed evidence directory.
- Reference evidence paths from the execution notes or final report.
- For GUI checks, capture the target window before and after the main action.
- For persistence checks, capture both the pre-restart and post-restart state.
- Record any fallback used, such as HWND capture, virtual desktop capture, keyboard navigation, or relative coordinates.
- Do not delete user data to clean up after tests. Use `test-reset --confirm-testeable` only for the disposable testable app identity. If a test creates data outside that identity, document the residual test project.

## Result Values

Use these result values consistently in every suite execution log:

- `PASS`: The expected result was fully observed and required evidence was captured.
- `FAIL`: The expected result was not observed, or a regression was confirmed.
- `PARTIAL`: The main behavior was observed but evidence, capture quality, or a secondary assertion was incomplete.
- `BLOCKED`: The case could not be completed because setup, tooling, environment, or an earlier dependency prevented execution.
- `NOT RUN`: The case is documented but has not been executed in the current run.

Every non-`PASS` result must include a short note explaining the reason and must reference any available evidence.

## Suite Document Conventions

Each suite file must follow the project lifecycle structure:

1. Title and scope paragraph.
2. Disposable test data and cleanup guidance.
3. Visual preconditions reference to `README.md#visual-test-environment`.
4. Deterministic testable app and reset guidance.
5. `## Execution Log` with run metadata and a case result table.
6. `Residual test data:` section.
7. `Automation gaps observed:` section.
8. Cases in ascending ID order using `Purpose`, `Preconditions`, `Steps`, `Expected Result`, `Evidence Required`, and `Pass/Fail Criteria`.

New suite documents that have not been executed yet should use `NOT RUN` for each case and `TBD` only in execution metadata fields that the tester fills during a real run.

The final case definitions must not contain `TBD`. Each case must have numbered `Steps` and concrete artifact names or artifact categories under `Evidence Required`.

## Current Baseline Seed

The 2026-06-13 end-to-end seeding run produced a PARTIAL result, not a baseline PASS.

Evidence root:

```text
C:\Users\maria\0_repos\AgentsCommander_ac\.ac\room-14-acceptance-testing\__agent_ac-cli-and-gui-tester\evidence\ui-regression-baseline-20260613-191000
```

Use that evidence for future targeted reruns of onboarding, project creation, agent creation, team creation, room activation, and restart persistence. Do not treat team/room coverage as passed from that run.

## Execution Order

Recommended phase order:

1. `01-project-lifecycle.md`
2. `02-onboarding-and-coding-agents.md`
3. `03-agent-lifecycle.md`
4. `04-team-and-workgroup-lifecycle.md`
5. `05-end-to-end-user-journey.md`
6. `06-agent-templates-agency.md`
7. `07-terminal-sessions.md`
8. `08-inter-agent-messaging.md`
9. `09-settings-and-persistence.md`
10. `10-windowing-and-multimonitor.md`

Within a functional file, run cases in ascending ID order unless the case says it is independent.

## Test-Code Duplication

Before adding or editing test cases, follow [test-code-duplication.md](test-code-duplication.md): repeats of 10 lines or more are hoisted into a data-only helper, and `npm run dup:changed` catches new clones before the regression matrices run.

## Linux desktop Rust suite

After this section, you have run the full Rust suite of the workspace on a Linux desktop host, one process per test. The run takes about 45 minutes on the verified host.

On a Linux desktop host, the single-process `cargo test` fails about 198 tests with this error:

```text
Failed to acquire ownership of main context, already acquired by another thread
```

Tests that build a real Wry app (`src-tauri/src/test_support.rs`) share one GTK main context per process. cargo-nextest gives each test its own process. The engineering standards require that (`standards/rust/RULES.md` in `mblua/engineering-standards`: "Run each ordinary test once in its own process to isolate shared state such as GTK"), and CI does it in the `cargo test` step of the `rust-test-linux` job (`.github/workflows/pr-regression-gates.yml`).

The single-process full `cargo test --lib` is not supported on a Linux desktop host and is not expected to pass.

### Prerequisites

- cargo-nextest. This route is verified with 0.9.152: `cargo nextest --version` prints `cargo-nextest 0.9.152 (26ebeda79 2026-11-13)`. CI installs 0.9.151 with `cargo install cargo-nextest --locked --version 0.9.151`.
- A terminal in your desktop session. The tests use the display variables the session sets: unlike CI, you do not start weston or change `GDK_BACKEND`.
- A Bash shell in `src-tauri`.

### Run the suite

Paste this block into Bash. Run one invocation at a time: a second test run of this workspace at the same time puts test processes in parallel again.

```bash
(
  set -eu
  # An inherited attribute such as declare -l can change the path that disk or links stores.
  if declare -p disk >/dev/null 2>&1 || declare -p links >/dev/null 2>&1; then
    echo "error: this shell already declares disk or links; unset them or use a new shell" >&2
    exit 1
  fi
  disk=$(mktemp -d "$HOME/t.XXXXXX")
  trap 'rm -rf -- "$disk"' EXIT
  links=$(mktemp -d /tmp/t.XXXXXX)
  trap 'rm -rf -- "$disk" "$links"' EXIT
  echo "$disk $links"
  empty=$disk/empty.toml
  : > "$empty"
  # disk: same device number as ../target, and one hard link inside it works.
  test "$(stat -c %d "$disk")" = "$(stat -c %d ../target)" ||
    { echo "error: $disk must be on the same device as ../target" >&2; exit 1; }
  ln "$empty" "$disk/link"
  # links: creating a subdirectory changes the link count of its parent.
  before=$(stat -c %h "$links")
  mkdir "$links/d"
  during=$(stat -c %h "$links")
  rmdir "$links/d"
  test "$before" != "$during" ||
    { echo "error: creating a subdirectory must change the link count of $links" >&2; exit 1; }
  export DBUS_SESSION_BUS_ADDRESS=unix:path=/nonexistent/ac-4599-no-session-bus NO_AT_BRIDGE=1
  suite=(cargo nextest run --locked --workspace --ignore-default-filter
    --config-file "$empty" --profile default --user-config-file none --color never
    --test-threads 1 --retries 0 --no-fail-fast --status-level pass)
  TMPDIR="$links" "${suite[@]}" -E 'package(=session-bridge)'
  TMPDIR="$disk" "${suite[@]}" -E 'not package(=session-bridge)'
)
```

The block prints the two directories it creates, then makes two serial runs: package `session-bridge`, then every other package. Each run ends with a `Summary` line. At `main` `9aa7b82e2`:

```text
     Summary [   9.118s] 43 tests run: 43 passed, 0 skipped
     Summary [2582.861s] 8706 tests run: 8706 passed (3 slow), 23 skipped
```

The block exits 0 when both runs pass. The two runs cover the whole workspace. At that commit, that is 43 + 8706 = 8749 tests run and 23 `#[ignore]` tests skipped: the same 8772 tests in 46 binaries that `cargo test --locked --workspace -- --list` lists.

Before any test starts, the block checks both directories. Two of the checks stop it with a message of their own:

| Message | Fix |
|---|---|
| `error: <dir> must be on the same device as ../target` | In the first `mktemp` line, replace `$HOME` with a directory on the same mount as the Cargo target directory. |
| `error: creating a subdirectory must change the link count of <dir>` | In the second `mktemp` line, replace `/tmp` with a directory that passes this check. The tmpfs `/tmp` of the verified host passes it. |

Any other setup command that fails also stops the block, with the error that the command prints. This includes the `ln` probe, which fails when it cannot create a hard link inside `disk`.

On exit, the `EXIT` trap removes only directories that the block created: each `trap` line names paths that `mktemp` has already returned in this run. Cleanup is not guaranteed. If you interrupt the block while it creates the directories, or the shell is killed, a directory can stay behind; remove only a path that the block printed. Never sweep shared `/tmp` to free space: other programs and test runs keep live files there.

Verified on Linux x86_64 with Hyprland on Wayland, btrfs `/home` and tmpfs `/tmp`, at `main` `9aa7b82e2`. Three pairs took 41 to 44 minutes each: two passed in full, and one had the intermittent failure of [#6034](https://github.com/mblua/AgentsCommander/issues/6034).

### Why each setting

| Setting | Why |
|---|---|
| `DBUS_SESSION_BUS_ADDRESS=unix:path=/nonexistent/ac-4599-no-session-bus`, `NO_AT_BRIDGE=1` | CI uses the same values ([#4599](https://github.com/mblua/AgentsCommander/issues/4599)). The address names a socket that does not exist, so the tests cannot reach your session bus. Without the two settings, 22 tests failed with `An object is already exported for the interface org.gtk.Application`; with them, none. The block exports them inside its subshell only, so your own shell keeps its session bus. |
| `disk`, the `TMPDIR` of every package except `session-bridge` | A private directory on the same mount as the Cargo target directory. The CLI test fixture (`link_or_copy_with` in `crates/cli-test-fixture/src/lib.rs`) places the `agentscommander` binary, about 950 MB, in a run root `ac-cli-run-*` under the temp directory: it attempts a hard link and, if the link fails for any reason, copies the file. A hard link needs both paths on one mount. The block compares the device numbers of `disk` and `../target` (`stat -c %d`) and creates one hard link inside `disk`; these checks do not prove that the fixture's link succeeds. On the verified host it succeeded: both paths had the same inode. With the default `/tmp`, a tmpfs with a user quota on the verified host, the copies of parallel runs caused 103 to 152 `Disk quota exceeded` failures. |
| `links`, the `TMPDIR` of `session-bridge` | A private directory on a filesystem where creating a subdirectory changes the link count of its parent, such as the tmpfs `/tmp` of the verified host; the block compares `stat -c %h` before and after `mkdir`. The test `terminal_snapshot_unix_helper_parent_link_churn_preserves_object_proof` (`crates/session-bridge/src/bin/agentscommander-api-helper/filesystem/tests.rs`) asserts that change, so it fails wherever the count stays the same. That was observed with the temp directory on btrfs ([#6027](https://github.com/mblua/AgentsCommander/issues/6027)). |
| `--test-threads 1` | One test process at a time. In parallel runs, mailbox tests interfere with each other ([#6023](https://github.com/mblua/AgentsCommander/issues/6023)). |
| `--config-file "$empty"`, `--ignore-default-filter`, `--profile default`, `--user-config-file none`, `--retries 0` | The run ignores repository and user nextest configuration and runs each test once, as the engineering standards prescribe. |

### If a test fails

When a test fails, the run lists it in a `FAIL` line after its `Summary` line and ends with `error: test run failed`, and the block stops there with exit status 100. This is confirmed for an ordinary test failure. A build error, a setup error or a timeout can end a run in another way.

Rerun the failing test alone before you treat it as a regression. Paste the block again with its two `TMPDIR=` lines replaced by the two lines below, and put the last field of your `FAIL` line in place of this test name. For a `session-bridge` test (its `FAIL` line names a binary that starts with `session-bridge`), use `"$links"` instead of `"$disk"`. `--exact` selects every test with that name, in any binary. At `main` `9aa7b82e2` the 8772 test names were all different, so one name selected one test.

```bash
  TMPDIR="$disk" "${suite[@]}" -- --exact \
    commands::session::reader_demand_tests::tests::restart::a_live_restart_transfers_the_reader_to_the_new_uuid
```

When the name selects one test, a pass ends with a `Summary` line that contains `1 test run: 1 passed`.

These open defects can fail a run:

| Issue | Test | When it fails |
|---|---|---|
| [#6034](https://github.com/mblua/AgentsCommander/issues/6034) | `commands::session::reader_demand_tests::tests::restart::a_live_restart_transfers_the_reader_to_the_new_uuid` | Intermittently on this route: once in four full serial runs, with `left: 2` and `right: 1`. It passed alone right after. |
| [#6023](https://github.com/mblua/AgentsCommander/issues/6023) | `session_request_result_sidecar_written_on_success` and `session_request_result_sidecar_written_on_rejection` in `phone::mailbox::tests::deliver_wake` | Observed in parallel runs, where these tests interfere with each other. Not seen in any serial run. |
| [#6027](https://github.com/mblua/AgentsCommander/issues/6027) | `filesystem::tests::terminal_snapshot_unix_helper_parent_link_churn_preserves_object_proof` | When creating a subdirectory leaves the link count of its temp directory unchanged. Observed with the temp directory on btrfs. With `TMPDIR="$links"` the test passed in every verified run. |

## Coding-Agent Compatibility Matrices

Per-coding-agent compatibility evidence — what was actually tested against each coding agent, when (UTC), on which OS, and with what result — lives in one matrix file per agent, following the shared checklist:

- [coding-agent-tests-template.md](coding-agent-tests-template.md) — the checklist every per-agent matrix follows.
- [coding-agent-compatibility-antigravity.md](coding-agent-compatibility-antigravity.md) — the first filled matrix (Antigravity / `agy`).

Matrices are added per issue [#1545](https://github.com/mblua/AgentsCommander/issues/1545). A row without an actual run stays `PENDING`; a `PASS` must name its evidence kind (live, unit, manual, or CI).
