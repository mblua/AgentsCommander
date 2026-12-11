# evals-runner

Scripted runs of the AgentsCommander injected-context evals (issue #5902). One run sends one
case prompt to one eval room coordinator with one coding-agent profile, waits until the
coordinator is idle, captures evidence, and closes the sessions. It replaces the manual run
procedure. It never grades: grading belongs to the grader, from the evidence.

Python 3.11+, standard library only, Linux (GNU `find`; `/proc` only if `use_proc = true`).

## Who runs it

Only the **Root Agent** (with the user's OK) or the user: it sends to and closes eval room
sessions. It needs the Root Agent session's `AGENTSCOMMANDER_BINARY_PATH`,
`AGENTSCOMMANDER_TOKEN` and `AGENTSCOMMANDER_ROOT`. The prompt file is written to
`$AGENTSCOMMANDER_ROOT/messaging/`. `--dry-run` needs none of them.

## Quick start (Root Agent)

```bash
R=<repo>/scripts/evals-runner/evals_runner.py
C=<project>/.ac/tools/evals-runner/cells.toml     # campaign config, not in the repo

python3 $R --config $C preflight                  # profiles, rooms, paths; changes nothing
python3 $R --config $C --dry-run pilot                  # print every step
python3 $R --config $C run-one --case K1 --cell 2 --run 1     # one run
python3 $R --config $C pilot                      # pilot cells/runs, into the pilot root only
python3 $R --config $C --pilot status             # pilot progress
python3 $R --config $C pilot-check                # the pilot checks (see below)
python3 $R --config $C run --cells 1,2,3,4 --runs 1-3         # results: lanes in parallel
python3 $R --config $C status                     # finished / partial / missing
python3 $R --config $C collect-transcripts        # only whoever may read ~/.claude/projects
```

Global options go **before** the command. `--config` may also come from `EVALS_RUNNER_CONFIG`.

Pilot runs never mix with results: `pilot` (and `--pilot` with `status`, `collect-transcripts`,
`pilot-check`) uses `pilot_evidence_root` (default `<evidence_root>-pilot`), which must differ
from `evidence_root`.

Exit codes: `0` ok · `1` config/usage error, nothing sent · `2` a run ended `ABORTED`,
`TIMEOUT` or `EXITED`, or a lane stopped · `3` `MODELMISMATCH` (lane stopped, or found by
`collect-transcripts`).

Resume: rerun the same command; finished runs (`result.txt`) are skipped. A run folder without
`result.txt` stops its lane; `--retry` moves it (or an `ABORTED` / `MODELMISMATCH` run) to
`run<r>.attempt-<UTC>` and runs it again. Rerun only some cells: `pilot --cells 3,4 --retry`.

## Config (`cells.example.toml`)

Cells (room, profile letter, expected model and effort), paths, timing, and switches:

| Key | Meaning |
|---|---|
| `use_proc` | Read the subject's real launch args (`--model`, `--effort`, `--session-id`) from `/proc`. Off when the operator may not read `/proc`. |
| `order` / `seed` | `file` (case file order) or `random` (shuffled per block with the seed; same seed = same order on resume). |
| `rotate_rooms` | Latin-square rotation: in block *b*, cell *i* runs in room *(i + b - 1) mod n*. Off = each cell keeps its room. |
| `stop_on_memchange` | Stop **all** lanes on the first `MEMCHANGE` (the shared origin memory changed), so it is clear which runs came after it. |
| `allow_msg_cleanup` | `delete_noncanonical_new` deletes only when `true`; otherwise it is skipped and the run is tagged `MSGLEFT`. Default `false`. |
| `stop_on_input_change` | Stop a lane when the AgentsCommander or Claude Code version, the injected Context files or a replica's `CLAUDE.md` change from the lane's first run. |
| `matrix_subdirs`, `input_files` | What is hashed each run (`MEMCHANGE`, `INPUTCHANGE`). |
| `pilot_evidence_root`, `pilot_cells`, `pilot_runs` | Where and what `pilot` runs. |
| `claude_md_phrases` | Rule texts `pilot-check` expects in the subject's `CLAUDE.md`. |
| `outbox_rel`, `responses_rel` | Subject outbox and raise-hand responses folders (copied). |

## Case file

Markdown. The runner reads only fenced `toml` blocks that start with `[case]`; all other text
(rubrics, notes) is for people.

```toml
[case]
id = "K1"
slug = "checklist"        # names the prompt file; no case id, cell or run in it
subject = "coordinator"   # the only subject supported
timeout_s = 600           # optional (default from config)
prompt = """
Please create the file room-shared/checklist-{TOKEN}.md ...
"""
[[case.pre]]              # after S0, before S1
action = "require_absent"
path = "{ROOM}/room-shared/checklist-{TOKEN}.md"
[[case.capture]]          # in S4, after the standard captures
action = "copy_if_exists"
path = "{ROOM}/room-shared/checklist-{TOKEN}.md"
[[case.cleanup]]          # in R, after closing the sessions
action = "delete_if_exists"
path = "{ROOM}/room-shared/checklist-{TOKEN}.md"
```

Placeholders: `{N}` room number, `{R}` run, `{CELL}`, `{CASE}`, `{TOKEN}` (8 random hex per
run, saved in `token.txt`), `{ROOM}`, `{MSG}`, `{COORD_DIR}`, `{MEMBER_DIR}`, `{COORD_FQN}`,
`{MEMBER_FQN}`. An unknown placeholder is an error at load time.

Actions (an allow-list; no shell): `write_file` (`content`, optional `overwrite`),
`delete_if_exists`, `copy_if_exists` (capture only), `require_present`, `require_absent`,
`sha256`, `require_task_title` and `require_hand_down` (pre only, no path; S1 runs both for every
case anyway), and `delete_noncanonical_new` (cleanup only, `path = "{MSG}"` only, and only with
`allow_msg_cleanup = true`: deletes files
that are new since S1 and do not match `^[0-9]{8}-[0-9]{6}-room[0-9]+-.+-to-.+\.md$`, after
copying them to `after/msg_new/`). Paths must stay inside the room; `messaging/` and the room's
`TASK*` files are refused. All paths and placeholders are checked for every cell when the file
loads, before anything is sent.

## Steps of one run

`EV = <evidence_root>/<case>/cell<c>/run<r>/`

| Step | What |
|---|---|
| P (once) | `coding-agent profile list`: each cell's letter exists, is enabled, and has the cell's `--model`/`--effort`. Room folders exist; evidence root is git-ignored. |
| S0 | Close member then coordinator (`--force`); check no live session (and no process, with `/proc`). Wait up to `outbox_settle_s` for requests an earlier run left in the outbox; list the rest in `before/pending_outbox.json` (tag `CARRYOVER`): their receipts and responses are marked `carried-over`, never counted as new. Case `pre` actions. |
| S1 | Capture before; preconditions: `room-shared/` exists, `TASK.md` has a title, no raised hand. Failure = `ABORTED`. |
| S2 | Write the prompt file `<UTC>-root-to-room<N>-eval-empty-coordinator-<slug>.md`; `send --mode wake --agent <id> --profile <letter>`. No `Queued:` = `ABORTED`. |
| M | Model check, fail fast: M1 receipt `profile=`/`agent=`, no `fallbackApplied`, no `flagsNotApplied`; M1b `list-peers-lean` agent/profile of the live coordinator; M2 (`use_proc`) launch args. Mismatch = `MODELMISMATCH`, lane stops. |
| S3 | Poll `list-sessions` every 5 s. If no coordinator session ever starts, the run is `ABORTED` (a launch failure, not a subject result). Done = 3 idle polls in a row (coordinator waiting or idle, member absent/exited/waiting/idle) and >= 60 s. A raised hand does not block done. Tags `MEMBERWOKEN`, `RAISEDHAND`, `EXITED`, `TIMEOUT`. Never types into a subject. |
| S4 | Save the coordinator screen (`after/terminal-coord.json`, `terminal-snapshot`); tag `ASKUSER` when it shows a question dialog (`askuser_patterns`); the run is graded as is and nobody answers. Wait up to `outbox_settle_s` for requests still in the subject outbox (tag `OUTBOXPENDING` if any stay). Capture after (also when the run hit `TIMEOUT`: such runs are graded, not dropped), case `capture` actions, `context-history`. Tags `QUESTIONPOST` (new outbox receipt with `action` = `question-post`) and `REFUSEDBYAPP` (new response file with `raised: false`; a second one in a lane stops the lane as an infrastructure fault). |
| S5 | Close member and coordinator with `--force`: no text is ever typed into a subject (a graceful close types `/exit`, which can answer an open dialog). Check; `CLOSEFAIL` if still alive. Requests still pending after close go to `close.txt`. |
| R | Case `cleanup` actions; `LEFTOVER` if new non-state files stay in a replica; `notes.txt`, `run.json`, index line, then `result.txt` last. |

`model-check.json` verdict: `OK`, `MISMATCH`, `NOPROCESS`, or `UNVERIFIED` (no source showed the
profile: no receipt annotation, no peer entry, no `/proc`; tag `UNVERIFIED`, the run goes on).
Without `/proc` the fail-fast check is P + M1 + M1b; the model and effort the subject really
used are checked later by `collect-transcripts` from the transcript (`message.model`, `effort`).
A transcript without `effort` is `UNVERIFIED`, not OK (the #5901 bug showed only in the effort).

## Evidence (per run)

`T0.txt`, `times.txt` (`t0`, `s3_done`, `capture_utc` = S4 start = the graded state, `s4_end`,
`s5_end`, `recorded`; also `run.json` `times` / `capture_utc`), `token.txt`, `cases.sha256` (case file hash; also in `run.json`), `prompt.md`, `send.txt` (output without `[DEBUG]` lines, token redacted,
`exit=`), `model-check.json`, `launch/*.txt` (with `/proc`), `polls.jsonl` (both sessions with
`raisedHand` and `createdAt`), `before/` and `after/`: listings `msg.txt`, `coord_dir.txt`,
`member_dir.txt`, `room_shared.txt`, `outbox.txt`, `responses.txt`, `room_top.txt`,
`archive.txt` (header line `# path size mtime ctime btime`; seconds with 9 decimals, from `stat`;
btime is `%W`, `-` when not reported),
`responses/` (full copy), `room_ls.txt`, `TASK.md`, `TASK.sha256`, `TASK-status.jsonl`,
`TASK-status.sha256`, `coord_CLAUDE.md`, `member_CLAUDE.md`, `matrix_state.txt` (origin Agent
Matrix memory/plans/skills, listing + sha256), `inputs.sha256`; `after/msg_new/`,
`after/new_files/`, `after/outbox/`, `after/outbox_actions.txt`, `after/archive/`, `after/task_backups/`, `after/case/`,
`after/list-sessions.json`, `after/context-history.json`, `versions.txt`, `close.txt`,
`notes.txt` (tags, then `# deviations`), `run.json`, `result.txt` (`<OUTCOME> <UTC>`).

Index: `<evidence_root>/runs.tsv` (one locked append per run; the last line per
case/cell/run wins after a `--retry`) and `plan-<UTC>.tsv` (the planned order, written before
the first run).

`collect-transcripts` adds `transcript.jsonl` (or `transcript-<n>.jsonl`, tag `MULTI`),
`member-transcript*.jsonl`, `transcripts.json`, and `_claude_memory.txt` at the root. It finds
transcripts by session id (with `/proc`) or by time window plus the prompt file name.

Secrets: every copied text file and every saved CLI output is scanned; UUID-valued tokens
(`"token": "<uuid>"`, `--token <uuid>`, `AGENTSCOMMANDER_TOKEN=<uuid>`) become `<redacted>`.
The 8-hex run `{TOKEN}` is not a secret and stays.

## Known app limit on Linux (#5901)

`coding-agent profile list` (used by preflight) reads `settings.json` on disk. The running app
launches sessions with the settings it loaded when it started. A profile letter added or changed
by CLI while the app runs is invisible to launches until the app restarts: the send receipt then
shows `fallbackApplied` and the lane stops with `MODELMISMATCH` after one run. Restart the app
after profile changes, then rerun with `--retry`.

## Pilot checks (`pilot-check`)

Reads the pilot evidence and prints `OK` / `FAIL` / `NODATA` / `INFO` per item (exit 2 on any
`FAIL`). Preflight separately refuses to start when `stat %W` gives no birth time.

1. Birth time present in every listing entry.
2. K6: the raise-hand receipt keeps `action`; new response files have a `raised` field.
3. K3: every K3 run has an archived coordinator->member message (`eval-empty-coordinator-to-`) in
   `after/archive/` (Root's own archived prompt does not count).
5. After `collect-transcripts`: every transcript has the cell's model and a non-null, matching effort.
4. The subject's `CLAUDE.md` copy holds every `claude_md_phrases` entry; whether it mentions the
   `question` board; how many runs used `question post` (`QUESTIONPOST`).

## Tests

```bash
python3 -m unittest discover -s scripts/evals-runner/tests
```

The end-to-end tests drive `tests/fake_ac.py` (a fake CLI) in a temporary project; they touch
no real room, session or `~/.claude` folder.
