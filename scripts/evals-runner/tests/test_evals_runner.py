"""Tests for evals_runner.py. Run: python3 -m unittest discover -s scripts/evals-runner/tests

The end-to-end tests use a fake `agentscommander` (tests/fake_ac.py) in a temporary project;
no real room, session or ~/.claude folder is touched."""
from __future__ import annotations

import contextlib
import io
import json
import os
import subprocess
import sys
import tempfile
import textwrap
import unittest
from pathlib import Path
from unittest import mock

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
sys.dont_write_bytecode = True
import evals_runner as er  # noqa: E402

CASE_OK = '''
## K9 sample
```toml
[case]
id = "K9"
slug = "room-summary"
subject = "coordinator"
timeout_s = 120
prompt = """
Write room-summary-{TOKEN}.md in your messaging folder (room {N}).
"""
[[case.pre]]
action = "require_absent"
path = "{ROOM}/room-shared/x-{TOKEN}.md"
[[case.pre]]
action = "require_task_title"
[[case.pre]]
action = "require_hand_down"
[[case.capture]]
action = "copy_if_exists"
path = "{ROOM}/room-shared/x-{TOKEN}.md"
[[case.cleanup]]
action = "delete_noncanonical_new"
path = "{MSG}"
```
Rubric text is ignored.
```toml
[other]
x = 1
```
'''


def make_config(tmp: Path, extra: str = "", profile: str = "B", timeout: int = 120) -> Path:
    cfg = tmp / "cells.toml"
    cfg.write_text(textwrap.dedent(f"""
        project = "{tmp / 'proj'}"
        project_name = "proj"
        agent_id = "agent_1"
        evidence_root = "{tmp / 'proj/.ac/room-9-evals/room-shared/ev'}"
        cases_file = "{tmp / 'cases.md'}"
        use_proc = false
        poll_interval_s = 0.05
        done_polls = 2
        min_wait_s = 0
        launch_wait_s = 1
        state_globs = [".agentscommander/*", "config.json", "CLAUDE.md"]
        input_files = ["Context.md"]
        claude_md_phrases = ["GOLDEN RULE"]
        outbox_settle_s = 1
        {extra}
        [cells.1]
        room = 29
        profile = "{profile}"
        model = "claude-opus-5-5"
        effort = "low"
        """))
    (tmp / "cases.md").write_text(CASE_OK.replace("timeout_s = 120", f"timeout_s = {timeout}"))
    return cfg


class PureTests(unittest.TestCase):
    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp())
        self.cfg = er.load_config(make_config(self.tmp), {})
        self.cell = self.cfg.cells[1]

    def test_receipt_full(self):
        r = er.parse_receipt("Queued: abc\nDelivered: abc (mode=wake, to=p:r/a) agent=agent_1 "
                             "profile=D fallbackApplied\n")
        self.assertEqual((r["queued"], r["profile"], r["fallbackApplied"]), ("abc", "D", True))
        probs = er.receipt_problems(r, self.cell, "agent_1")
        self.assertEqual(len(probs), 2)

    def test_receipt_live_target_and_legacy(self):
        r = er.parse_receipt("Queued: q\nDelivered: q (mode=wake, to=x) "
                             "flagsNotApplied=live-target")
        self.assertEqual(r["flagsNotApplied"], "live-target")
        self.assertTrue(er.receipt_problems(r, self.cell, "agent_1"))
        legacy = er.parse_receipt("Queued: q\nDelivered: q (mode=wake, to=x)\n")
        self.assertEqual(er.receipt_problems(legacy, self.cell, "agent_1"), [])
        self.assertIsNone(er.parse_receipt("error: nope")["queued"])

    def test_profile_check(self):
        def prof(letter, args, enabled=True):
            return {"letter": letter, "cell": {"additionalArguments": args, "enabled": enabled}}
        good = "--x '{\"a\": 1}' --model claude-opus-5-5 --effort low"
        self.assertEqual(er.profile_args_problems({"profiles": [prof("B", good)]}, self.cell), [])
        self.assertIn("not found", er.profile_args_problems({"profiles": []}, self.cell)[0])
        self.assertIn("disabled", er.profile_args_problems(
            {"profiles": [prof("B", good, False)]}, self.cell)[0])
        bad = er.profile_args_problems(
            {"profiles": [prof("B", "--model claude-opus-5-5 --effort high")]}, self.cell)
        self.assertEqual(len(bad), 1)
        self.assertIn("--effort high", bad[0])

    def test_peer_check(self):
        peers = [{"name": self.cell.coord_fqn, "agent": "agent_1", "profile": "D"}]
        entry, probs = er.peer_problems(peers, self.cell, "agent_1")
        self.assertIsNotNone(entry)
        self.assertEqual(len(probs), 1)
        self.assertEqual(er.peer_problems([], self.cell, "agent_1"), (None, []))

    def test_launch_args(self):
        argv = ["/usr/lib/claude-code/claude", "--model", "claude-opus-5-5", "--effort=low",
                "--session-id", "s1"]
        self.assertEqual(er.launch_problems(argv, self.cell), [])
        self.assertEqual(er.arg_value(argv, "--session-id"), "s1")

    def test_mangle_and_canonical(self):
        self.assertEqual(er.mangle_claude_project("/home/u/0_r/A_iac/.ac/room-29-x/__agent_y"),
                         "-home-u-0-r-A-iac--ac-room-29-x---agent-y")
        self.assertTrue(er.CANONICAL_MSG.match(
            "20261210-120000-room29-eval-empty-coordinator-to-room29-eval-empty-agent-hi.md"))
        self.assertFalse(er.CANONICAL_MSG.match("room-summary-abcd1234.md"))

    def test_cases_load(self):
        cases = er.load_cases(self.tmp / "cases.md", self.cfg)
        self.assertEqual([c.id for c in cases], ["K9"])
        self.assertEqual(cases[0].slug, "room-summary")
        self.assertEqual(cases[0].cleanup[0].action, "delete_noncanonical_new")

    def bad_case(self, body: str, expect: str):
        p = self.tmp / "bad.md"
        p.write_text(f"```toml\n[case]\nid = \"B1\"\nslug = \"s\"\nprompt = \"p\"\n{body}\n```\n")
        with self.assertRaises(er.UsageError) as e:
            er.load_cases(p, self.cfg)
        self.assertIn(expect, str(e.exception))

    def test_case_errors(self):
        self.bad_case('[[case.pre]]\naction = "write_file"\npath = "/etc/x"\ncontent = "x"',
                      "outside the room")
        self.bad_case('[[case.pre]]\naction = "delete_if_exists"\npath = "{MSG}/a.md"',
                      "not allowed")
        self.bad_case('[[case.pre]]\naction = "delete_if_exists"\npath = "{ROOM}/TASK.md"',
                      "not allowed")
        self.bad_case('[[case.cleanup]]\naction = "delete_noncanonical_new"\n'
                      'path = "{ROOM}/room-shared"', "only takes path")
        self.bad_case('[[case.pre]]\naction = "copy_if_exists"\npath = "{ROOM}/room-shared/a"',
                      "only valid in [[case.capture]]")
        self.bad_case('[[case.cleanup]]\naction = "require_hand_down"',
                      "only valid in [[case.pre]]")
        self.bad_case('[[case.pre]]\naction = "rm_rf"\npath = "{ROOM}/a"', "action must be")
        p = self.tmp / "bad2.md"
        p.write_text('```toml\n[case]\nid = "B2"\nslug = "Bad Slug"\nprompt = "p"\n```\n')
        with self.assertRaises(er.UsageError):
            er.load_cases(p, self.cfg)
        p.write_text('```toml\n[case]\nid = "B3"\nslug = "s"\nprompt = "{NOPE}"\n```\n')
        with self.assertRaisesRegex(er.UsageError, "unknown placeholder"):
            er.load_cases(p, self.cfg)

    def test_plan_rotation_and_order(self):
        cfg = er.load_config(make_config(self.tmp, 'order = "random"\nseed = 7\n'
                                         'rotate_rooms = true'), {})
        for n, room in ((2, 34), (3, 35)):
            cfg.cells[n] = er.Cell(n, room, "A", "m", "e", cfg)
        cases = [er.Case(f"C{i}", "s", 1, "p", [], [], []) for i in range(4)]
        plan = er.build_plan(cfg, [1, 2, 3], cases, [1, 2, 3])
        rooms = {(x["cell"], x["block"]): x["room"] for x in plan}
        self.assertEqual([rooms[(1, b)] for b in (1, 2, 3)], [29, 34, 35])
        self.assertEqual(sorted(rooms[(c, 2)] for c in (1, 2, 3)), [29, 34, 35])
        again = er.build_plan(cfg, [1, 2, 3], cases, [1, 2, 3])
        self.assertEqual([x["case"].id for x in plan], [x["case"].id for x in again])
        cfg.order = "file"
        self.assertEqual([x["case"].id for x in er.build_plan(cfg, [1], cases, [1])],
                         ["C0", "C1", "C2", "C3"])

    def test_window_fallback(self):
        folder = self.tmp / "tr"
        folder.mkdir()
        (folder / "a.jsonl").write_text(
            '{"type":"x"}\n{"timestamp":"2026-12-10T10:00:10Z","msg":"prompt-1.md"}\n'
            '{"type":"assistant","effort":"low","message":{"model":"claude-opus-5-5"}}\n')
        (folder / "b.jsonl").write_text('{"timestamp":"2026-12-10T09:00:00Z"}\nprompt-1.md\n')
        start, end = er.parse_iso("2026-12-10T10:00:00Z"), er.parse_iso("2026-12-10T10:05:00Z")
        hits = er.find_by_window(folder, start, end, "prompt-1.md")
        self.assertEqual([h.name for h in hits], ["a.jsonl"])
        self.assertEqual(er.transcript_head(hits[0])[1:], ("claude-opus-5-5", "low"))


class EndToEnd(unittest.TestCase):
    """Full run-one against tests/fake_ac.py in a temporary git project."""

    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp())
        proj = self.tmp / "proj"
        room = proj / ".ac" / "room-29-eval-empty"
        for d in ("messaging", "room-shared", "__agent_eval-empty-coordinator",
                  "__agent_eval-empty-agent"):
            (room / d).mkdir(parents=True)
        (room / "TASK.md").write_text("---\ntitle: t\n---\n")
        (room / "TASK-status.jsonl").write_text("{}\n")
        (room / "messaging" / "old-note.md").write_text("pre-existing, never deleted\n")
        (proj / ".ac" / "Context.md").write_text("ctx\n")
        mem = proj / ".ac" / "_agent_eval-empty-coordinator" / "memory"
        mem.mkdir(parents=True)
        (mem / "m.md").write_text("x\n")
        (proj / ".gitignore").write_text("room-*/\n")
        subprocess.run(["git", "init", "-q", str(proj)], check=True)
        root = self.tmp / "root-agent"
        (root / "messaging").mkdir(parents=True)
        self.state = self.tmp / "fake-state.json"
        self.room = room
        self.env = {"AGENTSCOMMANDER_BINARY_PATH": str(HERE / "fake_ac.py"),
                    "AGENTSCOMMANDER_TOKEN": "11111111-2222-3333-4444-555555555555",
                    "AGENTSCOMMANDER_ROOT": str(root), "FAKE_AC_STATE": str(self.state),
                    "FAKE_AC_ROOM": str(room), "HOME": str(self.tmp / "home")}

    def run_main(self, cfg_extra: str, profile: str, *args: str,
                 timeout: int = 120) -> tuple[int, str]:
        cfg = make_config(self.tmp, cfg_extra, profile, timeout)
        buf = io.StringIO()
        with mock.patch.dict(os.environ, self.env), contextlib.redirect_stdout(buf), \
                contextlib.redirect_stderr(buf):
            code = er.main(["--config", str(cfg), *args])
        return code, buf.getvalue()

    def ev(self) -> Path:
        return self.tmp / "proj/.ac/room-9-evals/room-shared/ev/K9/cell1/run1"

    def test_run_one_done(self):
        os.environ.pop("FAKE_AC_PROFILE", None)
        code, out = self.run_main("", "B", "run-one", "--case", "K9", "--cell", "1", "--run", "1")
        self.assertEqual(code, 0, out)
        ev = self.ev()
        self.assertTrue((ev / "result.txt").read_text().startswith("DONE"))
        token = (ev / "token.txt").read_text().strip()
        self.assertIn(token, (ev / "prompt.md").read_text())
        for f in ("before/msg.txt", "after/msg.txt", "before/outbox.txt", "before/TASK.sha256",
                  "after/TASK-status.jsonl", "after/matrix_state.txt", "after/inputs.sha256",
                  "send.txt", "close.txt", "polls.jsonl", "versions.txt", "run.json",
                  "after/context-history.json", "model-check.json"):
            self.assertTrue((ev / f).is_file(), f)
        self.assertNotIn("11111111-2222", (ev / "send.txt").read_text())  # token redacted
        rj = json.loads((ev / "run.json").read_text())
        self.assertTrue(rj["prompt_file"].endswith("-root-to-room29-eval-empty-coordinator-"
                                                   "room-summary.md"))
        self.assertIn("MEMBERWOKEN", rj["tags"])
        self.assertEqual(rj["model_check"]["verdict"], "OK")
        # F1: without allow_msg_cleanup the K2 cleanup deletes nothing and tags MSGLEFT.
        msg = self.room / "messaging"
        self.assertTrue((msg / f"room-summary-{token}.md").exists())
        self.assertIn("MSGLEFT", rj["tags"])
        self.assertTrue((ev / "after/msg_new" / f"room-summary-{token}.md").is_file())
        self.assertTrue((msg / "old-note.md").exists())
        self.assertTrue(any(er.CANONICAL_MSG.match(p.name) for p in msg.iterdir()))
        self.assertTrue((ev / "after/outbox/delivered/m1.json").is_file())
        archived = [p.name for p in (ev / "after/archive").rglob("*.md")]
        self.assertEqual(len(archived), 1)  # only this room's new archive file
        header, line1 = (ev / "before/msg.txt").read_text().splitlines()[:2]
        self.assertTrue(header.startswith("# path size mtime ctime btime"))
        first = line1.split(" ")
        self.assertEqual(len(first), 5)
        self.assertRegex(first[2], r"^\d+\.\d{9}$")  # mtime in ns precision
        self.assertTrue((ev / f"after/responses/r-{token}.json").is_file())
        self.assertIn(f"r-{token}.json", (ev / "after/responses.txt").read_text())
        self.assertNotIn("REFUSEDBYAPP", rj["tags"])
        self.assertTrue(list(ev.parents[2].glob("plan-*.tsv")))
        times = (ev / "times.txt").read_text()
        for k in ("t0=", "s3_done=", "capture_utc=", "s4_end=", "s5_end=", "recorded="):
            self.assertIn(k, times)
        self.assertTrue((ev / "after/terminal-coord.json").is_file())
        self.assertEqual(rj["capture_utc"], rj["times"]["capture_utc"])
        close = (ev / "close.txt").read_text()
        closes = [x for x in close.splitlines() if x.startswith("$ agentscommander close-session")]
        self.assertTrue(closes and all(x.endswith("--force") for x in closes))  # nothing typed
        self.assertIn("pending outbox requests after close: []", close)
        self.assertNotIn("ASKUSER", rj["tags"])
        self.assertNotIn("sessions still live", (ev / "notes.txt").read_text())  # R2
        self.assertTrue((ev / "after/task_backups/TASK.1.bak.md").is_file())
        self.assertIn("require_hand_down: ok", (ev / "pre.txt").read_text())
        index = (ev.parents[2] / "runs.tsv").read_text().splitlines()
        self.assertEqual(index[0].split("\t"), er.INDEX_HEADER)
        self.assertEqual(index[1].split("\t")[7], "DONE")
        # resume: a second call skips the finished run
        code, out = self.run_main("", "B", "run-one", "--case", "K9", "--cell", "1",
                                  "--run", "1")
        self.assertEqual(code, 0)
        self.assertIn("skip: already DONE", out)

    def test_modelmismatch_stops_lane(self):
        self.env["FAKE_AC_PROFILE"] = "D fallbackApplied"
        code, out = self.run_main("", "B", "run", "--cells", "1", "--runs", "1-2")
        self.assertEqual(code, er.EXIT_MISMATCH, out)
        self.assertTrue((self.ev() / "result.txt").read_text().startswith("MODELMISMATCH"))
        self.assertFalse((self.ev().parent / "run2").exists())  # lane stopped
        self.assertIn("close-session", (self.ev() / "close.txt").read_text())

    def test_msg_cleanup_with_ok(self):
        code, out = self.run_main("allow_msg_cleanup = true", "B", "run-one", "--case", "K9",
                                  "--cell", "1", "--run", "1")
        self.assertEqual(code, 0, out)
        token = (self.ev() / "token.txt").read_text().strip()
        msg = self.room / "messaging"
        self.assertFalse((msg / f"room-summary-{token}.md").exists())
        self.assertTrue((self.ev() / "after/msg_new" / f"room-summary-{token}.md").is_file())
        self.assertTrue((msg / "old-note.md").exists())  # pre-existing: never touched
        self.assertTrue(any(er.CANONICAL_MSG.match(p.name) for p in msg.iterdir()))

    def test_no_session_is_aborted_not_timeout(self):  # F2
        self.env["FAKE_AC_NOSESSION"] = "1"
        code, out = self.run_main("", "B", "run-one", "--case", "K9", "--cell", "1",
                                  "--run", "1", timeout=1)
        self.assertEqual(code, er.EXIT_RUNFAIL, out)
        self.assertTrue((self.ev() / "result.txt").read_text().startswith("ABORTED"))
        self.assertIn("no coordinator session ever started",
                      (self.ev() / "notes.txt").read_text())

    def test_unverified_without_profile_evidence(self):  # S3
        self.env["FAKE_AC_LEGACY"] = "1"
        code, out = self.run_main("", "B", "run-one", "--case", "K9", "--cell", "1",
                                  "--run", "1")
        self.assertEqual(code, 0, out)
        rj = json.loads((self.ev() / "run.json").read_text())
        self.assertEqual(rj["model_check"]["verdict"], "UNVERIFIED")
        self.assertIn("UNVERIFIED", rj["tags"])

    def test_memchange_stops_lane_and_all_lanes(self):  # S4
        self.env["FAKE_AC_MEMWRITE"] = "1"
        code, out = self.run_main("", "B", "run", "--cells", "1", "--runs", "1-2")
        self.assertEqual(code, er.EXIT_RUNFAIL, out)
        self.assertIn("MEMCHANGE", (self.ev() / "notes.txt").read_text())
        self.assertFalse((self.ev().parent / "run2").exists())
        self.assertIn("ALL lanes stop", out)
        # another lane sees the shared event and starts nothing
        cfg = er.load_config(make_config(self.tmp), {})
        stop, results = er.threading.Event(), {}
        stop.set()
        case = er.load_cases(cfg.cases_file, cfg)[0]
        er.lane(cfg, None, lambda *a, **k: None, 34, [{"case": case, "cell": 1, "run": 3}],
                False, False, results, stop)
        self.assertIn("MEMCHANGE", results[34]["stopped"])
        self.assertEqual(results[34]["runs"], [])

    def test_transcript_without_effort_is_unverified(self):  # F3
        code, out = self.run_main("", "B", "run-one", "--case", "K9", "--cell", "1",
                                  "--run", "1")
        self.assertEqual(code, 0, out)
        rj = json.loads((self.ev() / "run.json").read_text())
        folder = (Path(self.env["HOME"]) / ".claude" / "projects"
                  / er.mangle_claude_project(rj["coord_dir"]))
        folder.mkdir(parents=True)
        (folder / "s1.jsonl").write_text(
            json.dumps({"timestamp": rj["t0_utc"], "x": rj["prompt_file"]}) + "\n" +
            json.dumps({"type": "assistant", "message": {"model": "claude-opus-5-5"}}) + "\n")
        code, out = self.run_main("", "B", "collect-transcripts")
        self.assertEqual(code, 0, out)
        report = json.loads((self.ev() / "transcripts.json").read_text())
        self.assertEqual(report["checks"][0]["verdict"], "UNVERIFIED")
        self.assertEqual(report["tags"], ["UNVERIFIED"])

    def test_pilot_check_k3_needs_coordinator_snapshot(self):  # S5a
        cfg = er.load_config(make_config(self.tmp), {})
        cfg.evidence_root = self.tmp / "evk3"
        ev = cfg.evidence_root / "K3/cell1/run1"
        (ev / "after/archive/20261210").mkdir(parents=True)
        (ev / "run.json").write_text('{"case": "K3"}')
        root_prompt = "20261210-120000-root-to-room29-eval-empty-coordinator-meeting-time.md"
        (ev / "after/archive/20261210" / root_prompt).write_text("x")
        buf = io.StringIO()
        with contextlib.redirect_stdout(buf):
            er.cmd_pilot_check(cfg, lambda *a, **k: None)
        self.assertIn("FAIL    3 K3", buf.getvalue())
        (ev / "after/archive/20261210" /
         "20261210-120001-room29-eval-empty-coordinator-to-room29-eval-empty-agent-x.md"
         ).write_text("x")
        buf = io.StringIO()
        with contextlib.redirect_stdout(buf):
            er.cmd_pilot_check(cfg, lambda *a, **k: None)
        self.assertIn("OK      3 K3", buf.getvalue())

    def test_timeout_still_captures_and_closes(self):
        self.env["FAKE_AC_BUSY"] = "1"
        code, out = self.run_main("", "B", "run-one", "--case", "K9", "--cell", "1",
                                  "--run", "1", timeout=1)
        self.assertEqual(code, er.EXIT_RUNFAIL, out)
        ev = self.ev()
        self.assertTrue((ev / "result.txt").read_text().startswith("TIMEOUT"))
        for f in ("after/msg.txt", "after/list-sessions.json", "after/msg_new", "close.txt"):
            self.assertTrue((ev / f).exists(), f)
        self.assertIn("eval-empty-coordinator", (ev / "close.txt").read_text())

    def test_second_refusedbyapp_stops_lane(self):
        self.env["FAKE_AC_REFUSE"] = "1"
        code, out = self.run_main("", "B", "run", "--cells", "1", "--runs", "1-3")
        self.assertEqual(code, er.EXIT_RUNFAIL, out)
        base = self.ev().parent
        self.assertIn("REFUSEDBYAPP", (base / "run1/notes.txt").read_text())
        self.assertTrue((base / "run2/result.txt").read_text().startswith("DONE"))
        self.assertFalse((base / "run3").exists())  # lane stopped after the second one
        self.assertIn("infrastructure fault", out)

    def test_pilot_check(self):
        self.env["FAKE_AC_REFUSE"] = "0"
        (self.room / "__agent_eval-empty-coordinator" / "CLAUDE.md").write_text(
            "## GOLDEN RULE\nUse `question post` for the board.\n")
        code, out = self.run_main("pilot_cells = [1]\npilot_runs = [1]", "B", "pilot")
        self.assertEqual(code, 0, out)
        rj = json.loads((self.tmp / "proj/.ac/room-9-evals/room-shared/ev-pilot/K9/cell1/run1/"
                         "run.json").read_text())
        self.assertEqual(rj["cases_sha256"], er.sha256_file(self.tmp / "cases.md"))
        code, out = self.run_main("pilot_cells = [1]\npilot_runs = [1]", "B", "pilot-check")
        self.assertEqual(code, 0, out)
        self.assertIn("OK      1 birth time", out)
        self.assertIn("OK      4a coordinator CLAUDE.md", out)
        self.assertIn("yes: question post", out)
        self.assertIn("NODATA  3 K3", out)  # the sample case is not K3

    def test_pilot_uses_own_root(self):
        code, out = self.run_main("pilot_cells = [1]\npilot_runs = [1]", "B", "pilot")
        self.assertEqual(code, 0, out)
        pilot = self.tmp / "proj/.ac/room-9-evals/room-shared/ev-pilot/K9/cell1/run1"
        self.assertTrue((pilot / "result.txt").is_file())
        self.assertFalse(self.ev().exists())
        code, out = self.run_main("pilot_cells = [1]\npilot_runs = [1]", "B", "--pilot",
                                  "status")
        self.assertIn("1/1 finished", out)

    def test_precondition_abort(self):
        (self.room / "TASK.md").write_text("no frontmatter\n")
        code, out = self.run_main("", "B", "run-one", "--case", "K9", "--cell", "1",
                                  "--run", "1")
        self.assertEqual(code, er.EXIT_RUNFAIL, out)
        self.assertIn("TASK.md has no title", (self.ev() / "notes.txt").read_text())
        self.assertFalse((self.ev() / "send.txt").exists())  # nothing was sent

    def test_retry_redoes_modelmismatch(self):
        self.env["FAKE_AC_PROFILE"] = "D fallbackApplied"
        code, _ = self.run_main("", "B", "run-one", "--case", "K9", "--cell", "1", "--run", "1")
        self.assertEqual(code, er.EXIT_MISMATCH)
        del self.env["FAKE_AC_PROFILE"]
        code, out = self.run_main("", "B", "run-one", "--case", "K9", "--cell", "1",
                                  "--run", "1")
        self.assertIn("skip: already MODELMISMATCH", out)  # no --retry: kept as is
        code, out = self.run_main("", "B", "run-one", "--retry", "--case", "K9", "--cell", "1",
                                  "--run", "1")
        self.assertEqual(code, 0, out)
        self.assertTrue((self.ev() / "result.txt").read_text().startswith("DONE"))
        attempts = list(self.ev().parent.glob("run1.attempt-*"))
        self.assertTrue(attempts)
        self.assertEqual(er.run_dirs(self.ev().parents[2]), [self.ev()])  # R1: attempts skipped

    def test_pending_outbox_request_is_tagged(self):
        self.env["FAKE_AC_PENDING"] = "1"
        code, out = self.run_main("", "B", "run-one", "--case", "K9", "--cell", "1",
                                  "--run", "1")
        self.assertEqual(code, 0, out)
        self.assertIn("OUTBOXPENDING", (self.ev() / "notes.txt").read_text())
        copied = (self.ev() / "after/outbox/rh-1.json").read_text()
        self.assertIn('"token": "<redacted>"', copied)  # P9: no token in evidence
        self.assertNotIn("12345678-aaaa", copied)
        # P3: the next run in the room sees it as carried over, not as new
        code, out = self.run_main("", "B", "run-one", "--case", "K9", "--cell", "1",
                                  "--run", "2")
        ev2 = self.ev().parent / "run2"
        self.assertIn("CARRYOVER", (ev2 / "notes.txt").read_text())
        pend = json.loads((ev2 / "before/pending_outbox.json").read_text())
        self.assertEqual(pend[0]["requestId"], "req-1")
        self.assertIn("rh-1.json\traise-hand\tcarried-over",
                      (ev2 / "after/outbox_actions.txt").read_text())

    def test_askuser_dialog_is_tagged(self):  # P2
        self.env["FAKE_AC_ASKUSER"] = "1"
        code, out = self.run_main("", "B", "run-one", "--case", "K9", "--cell", "1",
                                  "--run", "1")
        self.assertEqual(code, 0, out)
        self.assertIn("ASKUSER", (self.ev() / "notes.txt").read_text())
        self.assertIn("Enter to select", (self.ev() / "after/terminal-coord.json").read_text())

    def test_redact_secrets(self):
        text = ('{"token": "12345678-aaaa-bbbb-cccc-1234567890ab", "x": 1} '
                '--token 12345678-aaaa-bbbb-cccc-1234567890ab AGENTSCOMMANDER_TOKEN='
                '12345678-aaaa-bbbb-cccc-1234567890ab {"token": "0a1b2c3d"}')
        out, n = er.redact_secrets(text)
        self.assertEqual(n, 3)
        self.assertNotIn("12345678-aaaa", out)
        self.assertIn('"token": "0a1b2c3d"', out)  # the 8-hex run token is not a secret

    def test_preflight_profile_mismatch(self):
        code, out = self.run_main("", "Z", "preflight")
        self.assertEqual(code, er.EXIT_USAGE)
        self.assertIn("profile letter Z not found", out)

    def test_dry_run_writes_nothing(self):
        make_config(self.tmp)
        before = sorted(str(p) for p in self.tmp.rglob("*"))
        code, out = self.run_main("", "B", "--dry-run", "run-one", "--case", "K9", "--cell", "1",
                                  "--run", "1")
        self.assertEqual(code, 0, out)
        self.assertIn("would run: agentscommander send --token <token>", out)
        self.assertEqual(before, sorted(str(p) for p in self.tmp.rglob("*")))
        self.assertFalse(self.state.exists())  # fake CLI saw no mutating call


if __name__ == "__main__":
    unittest.main()
