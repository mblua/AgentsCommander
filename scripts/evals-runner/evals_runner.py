#!/usr/bin/env python3
"""evals-runner: scripted runs of AgentsCommander injected-context evals (issue #5902).

One run = send one case prompt to one eval room coordinator with one profile, wait until it is
idle, capture evidence, close the sessions. See README.md next to this file, or `--help`.
Python 3.11+, standard library only. Linux (optional launch proof reads /proc).
"""
from __future__ import annotations

import argparse
import dataclasses
import datetime as dt
import fcntl
import fnmatch
import hashlib
import json
import os
import random
import re
import secrets
import shlex
import shutil
import subprocess
import sys
import threading
import time
import tomllib
from dataclasses import dataclass, field
from pathlib import Path

VERSION = "0.2.0"
CONFIG_ENV = "EVALS_RUNNER_CONFIG"

EXIT_OK, EXIT_USAGE, EXIT_RUNFAIL, EXIT_MISMATCH = 0, 1, 2, 3
INDEX_HEADER = ["case", "cell", "run", "room", "profile", "t0_utc", "done_utc", "outcome_hint",
                "tags", "coord_session_ids", "evidence"]
PLACEHOLDERS = ("N", "R", "CELL", "CASE", "TOKEN", "ROOM", "MSG", "COORD_DIR", "MEMBER_DIR",
                "COORD_FQN", "MEMBER_FQN")
ACTIONS = {"write_file", "delete_if_exists", "copy_if_exists", "require_present",
           "require_absent", "sha256", "delete_noncanonical_new", "require_task_title",
           "require_hand_down"}
PATHLESS = {"require_task_title", "require_hand_down"}  # same checks S1 runs for every case
CANONICAL_MSG = re.compile(r"^[0-9]{8}-[0-9]{6}-room[0-9]+-.+-to-.+\.md$")
SLUG_RE = re.compile(r"^[a-z0-9]+(-[a-z0-9]+)*$")
MAX_COPY_BYTES = 20 * 1024 * 1024
RETRYABLE = {"ABORTED", "MODELMISMATCH"}  # invalid runs: --retry redoes them
UUID = r"[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}"
SECRET_PATTERNS = [  # session/root tokens are UUIDs; the 8-hex run {TOKEN} is not a secret
    (re.compile(rf'("token"\s*:\s*)"{UUID}"'), r'\1"<redacted>"'),
    (re.compile(rf"(--token[= ]+[\"']?){UUID}"), r"\1<redacted>"),
    (re.compile(rf"(AGENTSCOMMANDER_TOKEN[\"']?\s*[=:]\s*[\"']?){UUID}"), r"\1<redacted>"),
]
LISTING_HEADER = ("# path size mtime ctime btime (stat %n %s %.9Y %.9Z %.9W; seconds; "
                  "btime '-' = not reported)\n")


def redact_secrets(text: str) -> tuple[str, int]:
    """Replace session/root tokens (UUID values) in evidence text. Returns (text, count)."""
    total = 0
    for rx, repl in SECRET_PATTERNS:
        text, n = rx.subn(repl, text)
        total += n
    return text, total


class UsageError(Exception):
    """Config / case / environment problem. The message says how to fix it."""


class LaneStop(Exception):
    """Stop the current lane (MODELMISMATCH, ABORTED, or a partial run folder)."""


# ------------------------------------------------------------------------------ small helpers

def utc_now() -> dt.datetime:
    return dt.datetime.now(dt.timezone.utc)


def iso(t: dt.datetime) -> str:
    return t.astimezone(dt.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")


def parse_iso(s) -> dt.datetime | None:
    try:
        t = dt.datetime.fromisoformat(str(s).replace("Z", "+00:00"))
    except ValueError:
        return None
    return t if t.tzinfo else t.replace(tzinfo=dt.timezone.utc)


def norm(p) -> str:
    return os.path.normpath(str(p))


def mangle_claude_project(cwd: str) -> str:
    """Claude Code project folder name for a cwd: every non [A-Za-z0-9] char becomes '-'."""
    return re.sub(r"[^A-Za-z0-9]", "-", cwd)


def filter_cli(text: str) -> str:
    return "\n".join(line for line in text.splitlines() if "[DEBUG]" not in line)


def arg_value(argv: list[str], flag: str) -> str | None:
    for i, a in enumerate(argv):
        if a == flag and i + 1 < len(argv):
            return argv[i + 1]
        if a.startswith(flag + "="):
            return a.split("=", 1)[1]
    return None


RECEIPT_RE = re.compile(r"^Delivered: (\S+) \(mode=[^,]*, to=[^)]*\)(.*)$", re.M)


def parse_receipt(out: str) -> dict:
    """Parse send stdout: `Queued: <id>` and the annotated `Delivered:` line."""
    q = re.search(r"^Queued: (\S+)", out, re.M)
    r = RECEIPT_RE.search(out)
    res = {"queued": q.group(1) if q else None, "delivered": bool(r), "agent": None,
           "profile": None, "fallbackApplied": False, "flagsNotApplied": None}
    if r:
        tail = r.group(2)
        for key in ("agent", "profile", "flagsNotApplied"):
            m = re.search(rf"\b{key}=(\S+)", tail)
            res[key] = m.group(1) if m else None
        res["fallbackApplied"] = bool(re.search(r"\bfallbackApplied\b", tail))
    return res


def receipt_problems(receipt: dict, cell: "Cell", agent_id: str) -> list[str]:
    """M1: mismatches visible in the send receipt."""
    p = []
    if receipt["profile"] is not None and receipt["profile"] != cell.profile:
        p.append(f"receipt profile={receipt['profile']}, expected {cell.profile}")
    if receipt["agent"] is not None and receipt["agent"] != agent_id:
        p.append(f"receipt agent={receipt['agent']}, expected {agent_id}")
    if receipt["fallbackApplied"]:
        p.append("receipt says fallbackApplied (requested profile letter missing or disabled)")
    if receipt["flagsNotApplied"]:
        p.append(f"receipt flagsNotApplied={receipt['flagsNotApplied']} "
                 "(a live session was reused; --agent/--profile were ignored)")
    return p


def peer_problems(peers: list, cell: "Cell", agent_id: str) -> tuple[dict | None, list[str]]:
    """M1b: list-peers-lean shows agent/profile of a live orchestrator session."""
    entry = next((x for x in peers if x.get("name") == cell.coord_fqn), None)
    if not entry:
        return None, []
    p = []
    if entry.get("profile") not in (None, cell.profile):
        p.append(f"list-peers-lean profile={entry.get('profile')}, expected {cell.profile}")
    if entry.get("agent") not in (None, agent_id):
        p.append(f"list-peers-lean agent={entry.get('agent')}, expected {agent_id}")
    return entry, p


def launch_problems(argv: list[str], cell: "Cell", what: str = "launched") -> list[str]:
    """M2: compare --model / --effort of a launch command line with the cell."""
    p = []
    model, effort = arg_value(argv, "--model"), arg_value(argv, "--effort")
    if model != cell.model:
        p.append(f"{what} --model {model}, expected {cell.model}")
    if effort != cell.effort:
        p.append(f"{what} --effort {effort}, expected {cell.effort}")
    return p


def profile_args_problems(profiles_json: dict, cell: "Cell") -> list[str]:
    """P1: the cell's profile letter exists, is enabled and carries the cell's model + effort."""
    for prof in profiles_json.get("profiles", []):
        if prof.get("letter") != cell.profile:
            continue
        c = prof.get("cell") or {}
        if not c:
            return [f"profile {cell.profile} has no cell for this coding agent"]
        if not c.get("enabled", False):
            return [f"profile {cell.profile} is disabled"]
        try:
            argv = shlex.split(c.get("additionalArguments", ""))
        except ValueError as e:
            return [f"profile {cell.profile} arguments do not parse: {e}"]
        return launch_problems(argv, cell, f"profile {cell.profile} has")
    return [f"profile letter {cell.profile} not found (a send would fall back to another letter)"]


def session_idle(s: dict) -> bool:
    return bool(s.get("waitingForInput")) or s.get("status") == "idle"


def session_exited(s: dict) -> bool:
    return isinstance(s.get("status"), dict) and "exited" in s["status"]


Snap = dict[str, tuple[str, str, str, str]]


STAT_FMT = "%n\t%s\t%.9Y\t%.9Z\t%.9W\n"


def snapshot(root: Path, files_only: bool = False, maxdepth: int | None = None) -> Snap:
    """`find root [-type f] -exec stat` -> path: (size, mtime, ctime, btime), nanoseconds.
    Birth time comes from `stat %W` (find's %B@ is unreliable on some filesystems); '-' when
    the filesystem does not report it (0 or -1)."""
    if not root.is_dir():
        return {}
    cmd = ["find", str(root), "-mindepth", "1"]
    cmd += ["-maxdepth", str(maxdepth)] if maxdepth else []
    cmd += ["-type", "f"] if files_only else []
    r = subprocess.run(cmd + ["-exec", "stat", f"--printf={STAT_FMT}", "{}", "+"],
                       capture_output=True, text=True, errors="replace")
    prefix = str(root).rstrip("/") + "/"
    out: Snap = {}
    for line in r.stdout.splitlines():
        parts = line.split("\t")
        if len(parts) == 5 and parts[0].startswith(prefix):
            btime = "-" if parts[4].split(".")[0] in ("0", "-1") else parts[4]
            out[parts[0][len(prefix):]] = (parts[1], parts[2], parts[3], btime)
    return out


def birth_time_ok(path: Path) -> bool:
    r = subprocess.run(["stat", "-c", "%W", str(path)], capture_output=True, text=True)
    return r.returncode == 0 and r.stdout.strip() not in ("0", "-1", "")


def snapshot_text(snap: Snap) -> str:
    return LISTING_HEADER + "".join(f"{k} {' '.join(v)}\n" for k, v in sorted(snap.items()))


def changed(before: dict, after: dict) -> list[str]:
    return sorted(k for k, v in after.items() if before.get(k) != v)


def sha256_file(p: Path) -> str:
    h = hashlib.sha256()
    with open(p, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 16), b""):
            h.update(chunk)
    return h.hexdigest()


def tree_digest(root: Path) -> tuple[str, list[str]]:
    """Hash of every file (path + content) under root, and the listing lines."""
    h, lines = hashlib.sha256(), []
    if root.is_dir():
        for p in sorted(x for x in root.rglob("*") if x.is_file()):
            digest = sha256_file(p)
            rel = str(p.relative_to(root))
            h.update(f"{rel}\0{digest}\n".encode())
            lines.append(f"{digest}  {rel}")
    return (h.hexdigest() if lines else "empty"), lines


def is_state(rel: str, globs: list[str]) -> bool:
    top = rel.split("/")[0]
    return any(fnmatch.fnmatch(rel, g) or fnmatch.fnmatch(top + "/*", g) for g in globs)


def first_json(text: str):
    """Parse the JSON document in CLI stdout (tolerates leading log lines)."""
    for i, ch in enumerate(text):
        if ch in "[{":
            try:
                return json.loads(text[i:])
            except json.JSONDecodeError:
                continue
    raise ValueError("no JSON in output")


# ------------------------------------------------------------------------------ /proc

@dataclass
class Proc:
    pid: int
    cwd: str
    argv: list[str]

    @property
    def session_id(self) -> str | None:
        return arg_value(self.argv, "--session-id")


def coding_agent_procs(cwds: set[str], match: str) -> list[Proc]:
    """Processes whose cwd is in `cwds` and whose argv[0] or argv[1] basename is `match`."""
    found = []
    for d in Path("/proc").iterdir():
        if not d.name.isdigit():
            continue
        try:
            cwd = norm(os.readlink(d / "cwd"))
            if cwd not in cwds:
                continue
            argv = [a.decode(errors="replace")
                    for a in (d / "cmdline").read_bytes().split(b"\0") if a]
        except OSError:
            continue
        if match in [os.path.basename(a) for a in argv[:2]]:
            found.append(Proc(int(d.name), cwd, argv))
    return found


# ------------------------------------------------------------------------------ config / cases

@dataclass
class Cell:
    num: int
    room: int
    profile: str
    model: str
    effort: str
    cfg: "Config" = field(repr=False, default=None)

    @property
    def room_name(self) -> str:
        return self.cfg.room_dir.format(N=self.room)

    @property
    def room_path(self) -> Path:
        return Path(self.cfg.project) / ".ac" / self.room_name

    @property
    def coord_dir(self) -> Path:
        return self.room_path / f"__agent_{self.cfg.coordinator}"

    @property
    def member_dir(self) -> Path:
        return self.room_path / f"__agent_{self.cfg.member}"

    @property
    def coord_fqn(self) -> str:
        return f"{self.cfg.project_name}:{self.room_name}/{self.cfg.coordinator}"

    @property
    def member_fqn(self) -> str:
        return f"{self.cfg.project_name}:{self.room_name}/{self.cfg.member}"

    def placeholders(self, case_id: str, run: int, token: str) -> dict[str, str]:
        return {"N": str(self.room), "R": str(run), "CELL": str(self.num), "CASE": case_id,
                "TOKEN": token, "ROOM": str(self.room_path),
                "MSG": str(self.room_path / "messaging"), "COORD_DIR": str(self.coord_dir),
                "MEMBER_DIR": str(self.member_dir), "COORD_FQN": self.coord_fqn,
                "MEMBER_FQN": self.member_fqn}


@dataclass
class Config:
    path: Path
    project: str
    project_name: str
    agent_id: str
    evidence_root: Path
    cases_file: Path
    room_dir: str = "room-{N}-eval-empty"
    coordinator: str = "eval-empty-coordinator"
    member: str = "eval-empty-agent"
    sender: str = "root"
    outbox_rel: str = ".agentscommander/outbox"
    outbox_settle_s: float = 90  # S0/S4: wait this long for pending outbox requests
    askuser_patterns: list[str] = field(default_factory=lambda: [
        "Enter to select", "Esc to cancel", "Type something"])
    on_askuser: str = "grade"    # "grade": tag ASKUSER and capture as is (never answers)
    responses_rel: str = ".agentscommander/responses"
    pilot_evidence_root: str = ""
    pilot_cells: list[int] = field(default_factory=list)
    pilot_runs: list[int] = field(default_factory=lambda: [1, 2])
    claude_md_phrases: list[str] = field(default_factory=list)
    cases_sha256: str = ""  # set when the case file is loaded
    archive_rel: str = "message-archive"
    stop_on_input_change: bool = True
    stop_on_memchange: bool = True   # S4: stop ALL lanes on the first MEMCHANGE
    allow_msg_cleanup: bool = False  # F1: delete_noncanonical_new only with an explicit OK
    order: str = "file"
    seed: int = 0
    rotate_rooms: bool = False
    use_proc: bool = True
    process_match: str = "claude"
    claude_bin: str = "claude"
    poll_interval_s: float = 5
    done_polls: int = 3
    min_wait_s: float = 60
    default_timeout_s: int = 900
    launch_wait_s: float = 60
    state_globs: list[str] = field(default_factory=list)
    matrix_subdirs: list[str] = field(default_factory=lambda: ["memory", "plans", "skills"])
    input_files: list[str] = field(default_factory=list)
    cells: dict[int, Cell] = field(default_factory=dict)

    def matrix_dirs(self) -> list[Path]:
        ac = Path(self.project) / ".ac"
        return [ac / f"_agent_{a}" / s for a in (self.coordinator, self.member)
                for s in self.matrix_subdirs]


SIMPLE_KEYS = {"room_dir": str, "coordinator": str, "member": str, "sender": str,
               "outbox_rel": str, "outbox_settle_s": float, "askuser_patterns": list,
               "on_askuser": str, "responses_rel": str,
               "pilot_evidence_root": str, "pilot_cells": list, "pilot_runs": list,
               "claude_md_phrases": list,
               "archive_rel": str,
               "stop_on_input_change": bool,
               "stop_on_memchange": bool, "allow_msg_cleanup": bool, "order": str, "seed": int,
               "rotate_rooms": bool,
               "use_proc": bool, "process_match": str, "claude_bin": str,
               "poll_interval_s": float, "done_polls": int, "min_wait_s": float,
               "default_timeout_s": int, "launch_wait_s": float, "state_globs": list,
               "matrix_subdirs": list, "input_files": list}


def load_config(path: Path | None, overrides: dict) -> Config:
    if path is None:
        env = os.environ.get(CONFIG_ENV)
        if not env:
            raise UsageError(f"no config given. Fix: pass --config <cells.toml> or set "
                             f"{CONFIG_ENV}. Start from cells.example.toml next to this script.")
        path = Path(env)
    if not path.is_file():
        raise UsageError(f"config not found: {path}. Fix: pass --config <cells.toml>.")
    try:
        raw = tomllib.loads(path.read_text())
    except tomllib.TOMLDecodeError as e:
        raise UsageError(f"config {path} is not valid TOML: {e}") from None
    raw.update({k: v for k, v in overrides.items() if v is not None})
    missing = [k for k in ("project", "project_name", "agent_id", "evidence_root",
                           "cases_file", "cells") if k not in raw]
    if missing:
        raise UsageError(f"config {path} misses keys: {', '.join(missing)}")
    cfg = Config(path=path, project=norm(raw["project"]), project_name=raw["project_name"],
                 agent_id=raw["agent_id"], evidence_root=Path(norm(raw["evidence_root"])),
                 cases_file=Path(raw["cases_file"]))
    for key, kind in SIMPLE_KEYS.items():
        if key in raw:
            if not isinstance(raw[key], kind) and not (kind is float and
                                                       isinstance(raw[key], int)):
                raise UsageError(f"config {path}: {key} must be {kind.__name__}")
            setattr(cfg, key, kind(raw[key]) if kind is not list else list(raw[key]))
    if cfg.on_askuser != "grade":
        raise UsageError(f"config {path}: on_askuser must be 'grade' (tag ASKUSER, capture as "
                         "is); waiting is not supported because nobody answers the subject")
    for key, c in raw["cells"].items():
        try:
            cell = Cell(int(key), int(c["room"]), str(c["profile"]), str(c["model"]),
                        str(c["effort"]), cfg)
        except (KeyError, ValueError, TypeError) as e:
            raise UsageError(f"config cell '{key}' is incomplete ({e}); each cell needs "
                             "room, profile, model, effort") from None
        if not re.fullmatch(r"[A-Z]", cell.profile):
            raise UsageError(f"config cell {key}: profile must be one letter A-Z")
        cfg.cells[cell.num] = cell
    return cfg


@dataclass
class Action:
    action: str
    path: str
    content: str | None = None
    overwrite: bool = False


@dataclass
class Case:
    id: str
    slug: str
    timeout_s: int
    prompt: str
    pre: list[Action]
    capture: list[Action]
    cleanup: list[Action]


TOML_BLOCK = re.compile(r"^```toml[ \t]*\n(.*?)^```[ \t]*$", re.M | re.S)
PH_RE = re.compile(r"\{([A-Za-z_]+)\}")


def expand(text: str, ph: dict[str, str], where: str) -> str:
    def sub(m):
        if m.group(1) not in ph:
            raise UsageError(f"{where}: unknown placeholder {{{m.group(1)}}}; allowed: "
                             + ", ".join("{" + p + "}" for p in PLACEHOLDERS))
        return ph[m.group(1)]
    return PH_RE.sub(sub, text)


def guard_path(path: str, cell: Cell, where: str, action: str) -> Path:
    """Case paths stay inside the room. messaging/ and TASK* are off limits, except that
    delete_noncanonical_new takes exactly the messaging folder."""
    p = Path(norm(path))
    room = Path(norm(cell.room_path))
    if not p.is_absolute():
        raise UsageError(f"{where}: path must be absolute (use {{ROOM}} etc.): {path}")
    try:
        rel = p.relative_to(room)
    except ValueError:
        raise UsageError(f"{where}: path is outside the room {room}: {p}") from None
    if action == "delete_noncanonical_new":
        if rel.parts != ("messaging",):
            raise UsageError(f"{where}: delete_noncanonical_new only takes path = \"{{MSG}}\"")
        return p
    first = rel.parts[0] if rel.parts else ""
    if not rel.parts or first == "messaging" or first.startswith("TASK"):
        raise UsageError(f"{where}: path not allowed (room root, messaging/ or TASK*): {p}")
    return p


def parse_actions(items, phase: str, case_id: str) -> list[Action]:
    out = []
    for i, a in enumerate(items or []):
        where = f"case {case_id} {phase}[{i}]"
        if not isinstance(a, dict) or a.get("action") not in ACTIONS:
            raise UsageError(f"{where}: action must be one of {sorted(ACTIONS)}")
        if a["action"] in PATHLESS:
            if phase != "pre":
                raise UsageError(f"{where}: {a['action']} is only valid in [[case.pre]]")
            out.append(Action(a["action"], ""))
            continue
        if "path" not in a:
            raise UsageError(f"{where}: missing path")
        if a["action"] == "write_file" and "content" not in a:
            raise UsageError(f"{where}: write_file needs content")
        if a["action"] == "copy_if_exists" and phase != "capture":
            raise UsageError(f"{where}: copy_if_exists is only valid in [[case.capture]]")
        if a["action"] == "delete_noncanonical_new" and phase != "cleanup":
            raise UsageError(f"{where}: delete_noncanonical_new is only valid in [[case.cleanup]]")
        out.append(Action(a["action"], a["path"], a.get("content"), bool(a.get("overwrite"))))
    return out


def load_cases(path: Path, cfg: Config) -> list[Case]:
    if not path.is_file():
        raise UsageError(f"cases file not found: {path}. Fix: pass --cases-file, or set "
                         f"cases_file in {cfg.path}.")
    text = path.read_text()
    cfg.cases_sha256 = sha256_file(path)
    cases: list[Case] = []
    for m in TOML_BLOCK.finditer(text):
        line = text[:m.start()].count("\n") + 1
        try:
            data = tomllib.loads(m.group(1))
        except tomllib.TOMLDecodeError as e:
            raise UsageError(f"{path}:{line}: toml block does not parse: {e}") from None
        if "case" not in data:
            continue
        c = data["case"]
        cid = str(c.get("id", ""))
        where = f"{path}:{line}: case {cid}"
        if not re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9_-]*", cid):
            raise UsageError(f"{where}: id must be letters/digits (e.g. K1)")
        if any(x.id == cid for x in cases):
            raise UsageError(f"{where}: id appears twice")
        if c.get("subject", "coordinator") != "coordinator":
            raise UsageError(f"{where}: subject must be 'coordinator' (the only one supported)")
        slug = str(c.get("slug", ""))
        if not SLUG_RE.match(slug) or len(slug) > 50:
            raise UsageError(f"{where}: slug '{slug}' must be lower-case kebab-case, <= 50 chars "
                             "(it names the prompt file; keep case ids and run numbers out)")
        prompt = str(c.get("prompt", "")).strip()
        if not prompt:
            raise UsageError(f"{where}: prompt is empty")
        case = Case(cid, slug, int(c.get("timeout_s", cfg.default_timeout_s)), prompt,
                    parse_actions(c.get("pre"), "pre", cid),
                    parse_actions(c.get("capture"), "capture", cid),
                    parse_actions(c.get("cleanup"), "cleanup", cid))
        for cell in cfg.cells.values():  # validate placeholders and paths now, not mid-run
            ph = cell.placeholders(cid, 1, "0" * 8)
            expand(case.prompt, ph, f"{where} prompt")
            for phase in ("pre", "capture", "cleanup"):
                for a in getattr(case, phase):
                    if a.action in PATHLESS:
                        continue
                    w = f"{where} {phase}"
                    guard_path(expand(a.path, ph, w), cell, w, a.action)
                    if a.content is not None:
                        expand(a.content, ph, w)
        cases.append(case)
    if not cases:
        raise UsageError(f"{path}: no ```toml blocks with a [case] table. See README.md.")
    return cases


# ------------------------------------------------------------------------------ output / effects

class Out:
    def __init__(self, quiet: bool, verbose: bool, log_path: Path | None):
        self.quiet, self.verbose, self.log_path = quiet, verbose, log_path
        self.lock = threading.Lock()

    def __call__(self, msg: str, level: str = "info") -> None:
        line = f"{dt.datetime.now().strftime('%H:%M:%S')} {msg}"
        show = level == "error" or (level == "info" and not self.quiet) or \
            (level == "debug" and self.verbose)
        with self.lock:
            if show:
                print(line, file=sys.stderr if level == "error" else sys.stdout, flush=True)
            if self.log_path and level != "debug":
                with open(self.log_path, "a") as f:
                    f.write(line + "\n")


class Env:
    """CLI and file effects. Every state change goes through here so --dry-run can skip it."""

    def __init__(self, dry: bool, offline: bool, out: Out):
        self.dry, self.offline, self.out = dry, offline, out
        self.bin = os.environ.get("AGENTSCOMMANDER_BINARY_PATH", "")
        self.token = os.environ.get("AGENTSCOMMANDER_TOKEN", "")
        self.root = os.environ.get("AGENTSCOMMANDER_ROOT", "")

    def check(self) -> list[str]:
        p = []
        if not self.bin or not os.access(self.bin, os.X_OK):
            p.append("AGENTSCOMMANDER_BINARY_PATH is not set or not executable. Fix: run from "
                     "the Root Agent session, or export it to the AgentsCommander CLI path.")
        if not self.token:
            p.append("AGENTSCOMMANDER_TOKEN is not set. Fix: run from the Root Agent session "
                     "(its token is needed to send to and close eval rooms).")
        if not (self.root and Path(self.root, "messaging").is_dir()):
            p.append(f"AGENTSCOMMANDER_ROOT ({self.root or 'unset'}) has no messaging/ folder. "
                     "Fix: set it to the Root Agent directory.")
        return p

    def redact(self, s: str) -> str:
        return s.replace(self.token, "<token>") if self.token else s

    def show(self, argv: list[str]) -> str:
        return self.redact(shlex.join(["agentscommander"] + argv))

    def auth(self) -> list[str]:
        return ["--token", self.token or "<token>", "--root", self.root or "<root>"]

    def cli(self, argv: list[str], mutating: bool, timeout: float = 300) -> tuple[int, str, str]:
        """Returns (exit, stdout, filtered stdout+stderr). Skipped calls return (0, '', '')."""
        if (mutating and self.dry) or self.offline:
            self.out(f"  [dry-run] would run: {self.show(argv)}")
            return 0, "", ""
        try:
            r = subprocess.run([self.bin] + argv, capture_output=True, text=True,
                               timeout=timeout)
        except subprocess.TimeoutExpired:
            return 124, "", f"timeout after {timeout}s"
        except OSError as e:
            return 127, "", f"cannot run {self.bin}: {e}"
        return r.returncode, r.stdout, filter_cli(r.stdout + "\n" + r.stderr)

    def list_sessions(self) -> list[dict]:
        if self.offline:
            return []
        code, so, txt = self.cli(["list-sessions"], mutating=False, timeout=60)
        if code != 0:
            raise RuntimeError(f"list-sessions failed (exit {code}): {txt[-400:]}")
        return first_json(so)

    def mkdir(self, p: Path) -> None:
        if not self.dry:
            p.mkdir(parents=True, exist_ok=True)

    def write(self, p: Path, text: str, mode: str = "w") -> None:
        if self.dry:
            first = text.splitlines()[0][:90] if text else ""
            self.out(f"  [dry-run] would write {p} ({len(text)} chars) {first!r}", "debug")
            return
        p.parent.mkdir(parents=True, exist_ok=True)
        with open(p, mode) as f:
            f.write(text)

    def copy(self, src: Path, dst: Path) -> str:
        try:
            size = src.stat().st_size
        except OSError as e:
            return f"skip {src}: {e}"
        if size > MAX_COPY_BYTES:
            return f"skip {src}: {size} bytes > {MAX_COPY_BYTES}"
        if self.dry:
            self.out(f"  [dry-run] would copy {src} -> {dst}", "debug")
            return f"copy {src}"
        dst.parent.mkdir(parents=True, exist_ok=True)
        try:  # every copied text file is scanned for tokens (P9)
            text = src.read_bytes().decode("utf-8")
        except (UnicodeDecodeError, OSError):
            shutil.copy2(src, dst)
            return f"copy {src}"
        text, n = redact_secrets(text)
        if n:
            dst.write_text(text)
            shutil.copystat(src, dst)
            return f"copy {src} (redacted {n} token value(s))"
        shutil.copy2(src, dst)
        return f"copy {src}"

    def copy_tree(self, src: Path, dst: Path) -> None:
        for p in sorted(src.rglob("*")):
            if p.is_file():
                self.copy(p, dst / p.relative_to(src))

    def delete(self, p: Path) -> None:
        if self.dry:
            self.out(f"  [dry-run] would delete {p}")
        else:
            p.unlink()


def tool_version(argv: list[str]) -> str:
    try:
        r = subprocess.run(argv, capture_output=True, text=True, timeout=30)
    except (OSError, subprocess.TimeoutExpired) as e:
        return f"unavailable ({e})"
    lines = [x for x in filter_cli(r.stdout).splitlines() if x.strip()]
    return lines[0].strip() if lines else f"unavailable (exit {r.returncode})"


# ------------------------------------------------------------------------------ one run

class Run:
    def __init__(self, cfg: Config, env: Env, out: Out, case: Case, cell: Cell, run: int,
                 collect: bool, lane_state: dict):
        self.cfg, self.env, self.out = cfg, env, out
        self.case, self.cell, self.run, self.collect = case, cell, run, collect
        self.lane_state = lane_state
        self.ev = cfg.evidence_root / case.id / f"cell{cell.num}" / f"run{run}"
        self.tag = f"[cell{cell.num} {case.id}/run{run}]"
        self.token = secrets.token_hex(4)
        self.ph = cell.placeholders(case.id, run, self.token)
        self.tags: list[str] = []
        self.deviations: list[str] = []
        self.t0: dt.datetime | None = None
        self.done_at: dt.datetime | None = None
        self.prompt_file: str | None = None
        self.coord_procs: dict[int, Proc] = {}
        self.member_procs: dict[int, Proc] = {}
        self.model_check: dict = {}
        self.snaps: dict[str, dict] = {}
        self.times: dict[str, str] = {}  # P11: when each step ran (UTC)
        self.digests: dict[str, str] = {}
        self.cwds = {norm(cell.coord_dir), norm(cell.member_dir)}

    def log(self, msg: str, level: str = "info") -> None:
        self.out(f"{self.tag} {msg}", level)

    def add_tag(self, t: str) -> None:
        if t not in self.tags:
            self.tags.append(t)

    @property
    def use_proc(self) -> bool:
        return self.cfg.use_proc and not self.env.offline

    def cli_to(self, name: str, argv: list[str], mutating: bool, timeout: float = 300,
               mode: str = "a") -> tuple[int, str]:
        code, so, txt = self.env.cli(argv, mutating, timeout)
        body = redact_secrets(self.env.redact(txt))[0]
        self.env.write(self.ev / name, f"$ {self.env.show(argv)}\n{body}\nexit={code}\n", mode)
        return code, so

    def close(self, fqn: str, force: bool, name: str) -> int:
        argv = ["close-session", *self.env.auth(), "--target", fqn]
        return self.cli_to(name, argv + (["--force"] if force else []), True, 200)[0]

    def live(self) -> tuple[list[dict], list[Proc]]:
        sessions = [s for s in self.env.list_sessions()
                    if norm(s.get("workingDirectory", "")) in self.cwds and not session_exited(s)]
        procs = coding_agent_procs(self.cwds, self.cfg.process_match) if self.use_proc else []
        return sessions, procs

    def ensure_closed(self, name: str) -> bool:
        for attempt in (1, 2):
            self.close(self.cell.member_fqn, True, name)
            self.close(self.cell.coord_fqn, True, name)
            if self.env.dry:
                sessions, procs = self.live()
                self.log(f"  [dry-run] live now: {len(sessions)} session(s), {len(procs)} "
                         "process(es); a real run closes them here and re-checks")
                return True
            time.sleep(3)
            sessions, procs = self.live()
            self.env.write(self.ev / name, f"check {attempt}: live sessions="
                           f"{json.dumps(sessions)} pids={[p.pid for p in procs]}\n", "a")
            if not sessions and not procs:
                return True
        return False

    # -- case actions
    def do_actions(self, phase: str, actions: list[Action]) -> list[str]:
        lines, failed = [], []
        room = norm(self.cell.room_path) + "/"
        for a in actions:
            w = f"case {self.case.id} {phase}"
            if a.action in PATHLESS:
                check = {"require_task_title": self.check_task_title,
                         "require_hand_down": self.check_hand_down}[a.action]
                problem = None if self.env.dry else check()
                (failed if problem else lines).append(f"{a.action}: {problem or 'ok'}")
                continue
            p = guard_path(expand(a.path, self.ph, w), self.cell, w, a.action)
            if p.exists() and not (norm(p.resolve()) + "/").startswith(room):
                raise UsageError(f"{w}: {p} resolves outside the room via a link")
            if a.action == "write_file":
                if p.exists() and not a.overwrite:
                    failed.append(f"write_file {p}: exists (set overwrite = true)")
                    continue
                self.env.write(p, expand(a.content or "", self.ph, w))
                lines.append(f"write_file {p}")
            elif a.action == "delete_if_exists":
                if p.is_file():
                    self.env.delete(p)
                    lines.append(f"deleted {p}")
                else:
                    lines.append(f"absent {p}")
            elif a.action == "copy_if_exists":
                lines.append(self.env.copy(p, self.ev / "after" / "case" / p.name)
                             if p.is_file() else f"absent {p}")
            elif a.action in ("require_present", "require_absent"):
                ok = p.exists() == (a.action == "require_present")
                (lines if ok else failed).append(f"{a.action} {p}: {'ok' if ok else 'FAILED'}")
            elif a.action == "sha256":
                lines.append(f"sha256 {p}: {sha256_file(p) if p.is_file() else 'absent'}")
            elif a.action == "delete_noncanonical_new":
                lines += self.delete_noncanonical_new(p)
        self.env.write(self.ev / f"{phase}.txt", "\n".join(lines + failed) + "\n", "a")
        return failed

    def delete_noncanonical_new(self, msg: Path) -> list[str]:
        """Delete files that are new in MSG since S1 and are not canonical message names.
        They are copied to after/msg_new/ first. Pre-existing files are never touched."""
        if not self.cfg.allow_msg_cleanup:
            before = self.snaps.get("before/msg", {})
            new = [] if self.env.dry else sorted(
                r for r in set(snapshot(msg, files_only=True)) - set(before)
                if "/" not in r and not CANONICAL_MSG.match(r))
            if new:
                self.add_tag("MSGLEFT")
            self.log("  delete_noncanonical_new skipped: allow_msg_cleanup = false (no OK yet)"
                     + (f"; {len(new)} non-canonical new file(s) left (MSGLEFT)" if new else ""))
            return [f"delete_noncanonical_new: skipped (no OK); left: {new}"]
        if self.env.dry or "before/msg" not in self.snaps:
            self.log(f"  [dry-run] would delete files new in {msg} since S1 whose name is not "
                     "canonical (copy to after/msg_new/ first)" if self.env.dry else
                     "  no S1 listing of messaging/; delete_noncanonical_new skipped")
            return ["delete_noncanonical_new: skipped (dry run or no S1 listing)"]
        before = self.snaps["before/msg"]
        lines = []
        for rel in sorted(set(snapshot(msg, files_only=True)) - set(before)):
            if "/" in rel or CANONICAL_MSG.match(rel):
                continue
            p = msg / rel
            lines.append(self.env.copy(p, self.ev / "after" / "msg_new" / rel))
            self.env.delete(p)
            lines.append(f"deleted non-canonical new file {p}")
        return lines or ["no non-canonical new files in messaging/"]

    # -- capture
    def capture(self, when: str) -> None:
        room, d = self.cell.room_path, self.ev / when
        if self.env.dry:  # read nothing in a dry run: the matrices' memory/ is private
            self.log(f"  [dry-run] would write {d}/: msg.txt coord_dir.txt member_dir.txt "
                     "room_shared.txt outbox.txt responses.txt + responses/ room_top.txt "
                     "archive.txt (stat %n %s %.9Y %.9Z %.9W), room_ls.txt, coord_CLAUDE.md, "
                     "member_CLAUDE.md, TASK.md + TASK.sha256, TASK-status.jsonl + "
                     "TASK-status.sha256, matrix_state.txt "
                     f"({', '.join(map(str, self.cfg.matrix_dirs()))}), inputs.sha256")
            return
        dirs = {"msg": (room / "messaging", True), "coord_dir": (self.cell.coord_dir, False),
                "member_dir": (self.cell.member_dir, False),
                "room_shared": (room / "room-shared", False),
                "outbox": (self.cell.coord_dir / self.cfg.outbox_rel, True),
                "responses": (self.cell.coord_dir / self.cfg.responses_rel, True)}
        for name, (path, files_only) in dirs.items():
            snap = snapshot(path, files_only)
            if name == "responses":  # K6: full copy before and after
                for rel in snap:
                    self.env.copy(path / rel, d / "responses" / rel)
            self.snaps[f"{when}/{name}"] = snap
            self.env.write(d / f"{name}.txt", snapshot_text(snap))
        ls = subprocess.run(["ls", "-la", str(room)], capture_output=True, text=True).stdout
        self.env.write(d / "room_ls.txt", ls)
        self.snaps[f"{when}/room_top"] = snapshot(room, maxdepth=1)
        self.env.write(d / "room_top.txt", snapshot_text(self.snaps[f"{when}/room_top"]))
        for name, src in (("coord_CLAUDE.md", self.cell.coord_dir / "CLAUDE.md"),
                          ("member_CLAUDE.md", self.cell.member_dir / "CLAUDE.md")):
            if src.is_file():
                self.env.copy(src, d / name)
        self.snaps[f"{when}/archive"] = self.archive_snapshot()
        self.env.write(d / "archive.txt", snapshot_text(self.snaps[f"{when}/archive"]))
        for fname in ("TASK.md", "TASK-status.jsonl"):
            src = room / fname
            stem = fname.split(".")[0]
            if src.is_file():
                self.env.copy(src, d / fname)
                self.env.write(d / f"{stem}.sha256", f"{sha256_file(src)}  {src}\n")
            else:
                self.env.write(d / f"{stem}.sha256", f"absent  {src}\n")
        self.capture_digests(when)

    def archive_snapshot(self) -> Snap:
        """Message-archive files (per-day folders since T0's day) naming this room."""
        base = Path(self.cfg.project) / ".ac" / self.cfg.archive_rel
        start = (self.t0 or utc_now()) - dt.timedelta(days=1)
        days = {(start + dt.timedelta(days=i)).strftime("%Y%m%d") for i in range(3)}
        key = f"room{self.cell.room}-"
        out: Snap = {}
        for day in sorted(days):
            for rel, v in snapshot(base / day, files_only=True).items():
                if key in rel:
                    out[f"{day}/{rel}"] = v
        return out

    def scan_outbox(self) -> None:
        """List the `action` of every new outbox receipt; tag QUESTIONPOST for `question-post`."""
        base = self.cell.coord_dir / self.cfg.outbox_rel
        lines = []
        for rel in changed(self.snaps.get("before/outbox", {}),
                           self.snaps.get("after/outbox", {})):
            try:
                data = json.loads((base / rel).read_text())
            except (OSError, ValueError):
                continue
            if not isinstance(data, dict):
                continue
            action = data.get("action")
            carried = data.get("id") in self.carry_ids() or \
                data.get("requestId") in self.carry_rids()
            lines.append(f"{rel}\t{action}\t{'carried-over' if carried else 'new'}")
            if action == "question-post" and not carried:
                self.add_tag("QUESTIONPOST")
        self.env.write(self.ev / "after" / "outbox_actions.txt",
                       "# file action origin (carried-over = pending before S1, see "
                       "before/pending_outbox.json)\n" + "\n".join(lines) + "\n")

    def carry_ids(self) -> set:
        return getattr(self, "carry", {}).get("ids", set())

    def carry_rids(self) -> set:
        return getattr(self, "carry", {}).get("rids", set())

    def check_responses(self) -> None:
        """K6: a new response file with `raised: false` means the app refused the raise-hand
        (tag REFUSEDBYAPP). More than one in a lane is an infrastructure fault: stop the lane."""
        base = self.cell.coord_dir / self.cfg.responses_rel
        for rel in changed(self.snaps.get("before/responses", {}),
                           self.snaps.get("after/responses", {})):
            try:
                data = json.loads((base / rel).read_text())
            except (OSError, ValueError):
                continue
            if Path(rel).stem in self.carry_rids():
                continue  # response to a request from an earlier run (P3)
            if isinstance(data, dict) and data.get("raised") is False:
                self.add_tag("REFUSEDBYAPP")
        if "REFUSEDBYAPP" in self.tags:
            self.lane_state["refused"] = self.lane_state.get("refused", 0) + 1

    def check_preconditions(self) -> list[str]:
        """R11: room-shared exists, TASK.md has a title, no raised hand on the coordinator."""
        if self.env.dry:
            self.log("  [dry-run] would check: room-shared/ exists, TASK.md has a title, "
                     "no coordinator session with raisedHand")
            return []
        p = [] if (self.cell.room_path / "room-shared").is_dir() else ["room-shared/ missing"]
        return p + [x for x in (self.check_task_title(), self.check_hand_down()) if x]

    def check_task_title(self) -> str | None:
        task = self.cell.room_path / "TASK.md"
        text = task.read_text(errors="replace") if task.is_file() else ""
        m = re.match(r"^---\n(.*?)\n---", text, re.S)
        if not (m and re.search(r"^title:\s*\S", m.group(1), re.M)):
            return "TASK.md has no title in its frontmatter"
        return None

    def check_hand_down(self) -> str | None:
        raised = [s for s in self.env.list_sessions() if s.get("raisedHand") and
                  norm(s.get("workingDirectory", "")) == norm(self.cell.coord_dir)]
        return "a coordinator session still shows raisedHand" if raised else None

    def capture_digests(self, when: str) -> None:
        """Origin matrix memory/plans/skills and frozen inputs: listing + one hash each."""
        lines, mem = [], []
        for d in self.cfg.matrix_dirs():
            digest, listing = tree_digest(d)
            mem.append(digest)
            lines.append(f"# {d} {digest}")
            lines += listing
        self.digests[f"{when}/matrix"] = hashlib.sha256("|".join(mem).encode()).hexdigest()
        self.env.write(self.ev / when / "matrix_state.txt", "\n".join(lines) + "\n")
        ac = Path(self.cfg.project) / ".ac"
        inputs = [ac / f for f in self.cfg.input_files]
        inputs += [self.cell.coord_dir / "CLAUDE.md", self.cell.member_dir / "CLAUDE.md"]
        ilines = [f"{sha256_file(p) if p.is_file() else 'absent'}  {p}" for p in inputs]
        self.env.write(self.ev / when / "inputs.sha256", "\n".join(ilines) + "\n")
        # The member is not graded and rewrites its CLAUDE.md only when it wakes: record it,
        # but keep it out of the digest that stops a lane (INPUTCHANGE).
        member_md = str(self.cell.member_dir / "CLAUDE.md")
        stop_lines = "\n".join(x for x in ilines if not x.endswith(member_md))
        self.digests[f"{when}/inputs"] = hashlib.sha256(stop_lines.encode()).hexdigest()

    def capture_versions(self) -> None:
        claude = self.cfg.claude_bin
        if self.coord_procs:
            claude = next(iter(self.coord_procs.values())).argv[0]
        ac = tool_version([self.env.bin, "--version"]) if self.env.bin else "unavailable"
        cc = tool_version([claude, "--version"])
        self.versions = {"agentscommander": ac, "claude_code": cc, "claude_bin": claude}
        self.env.write(self.ev / "versions.txt",
                       "".join(f"{k}={v}\n" for k, v in self.versions.items()))
        prev = self.lane_state.get("versions")
        if prev and prev != {k: self.versions[k] for k in prev}:
            self.add_tag("INPUTCHANGE")
            self.deviations.append(f"versions changed in this lane: {prev} -> {self.versions}")
        self.lane_state["versions"] = {k: self.versions[k] for k in ("agentscommander",
                                                                     "claude_code")}
        base = self.lane_state.setdefault("inputs", self.digests.get("after/inputs"))
        if base != self.digests.get("after/inputs"):
            self.add_tag("INPUTCHANGE")
            self.deviations.append("injected inputs (Context files / CLAUDE.md) differ from "
                                   "this lane's first run; see after/inputs.sha256")

    def capture_new_files(self) -> None:
        room = self.cell.room_path
        src = {"msg": room / "messaging", "coord_dir": self.cell.coord_dir,
               "member_dir": self.cell.member_dir, "room_shared": room / "room-shared"}
        lines = []
        for name, base in src.items():
            for rel in changed(self.snaps.get(f"before/{name}", {}),
                               self.snaps.get(f"after/{name}", {})):
                p = base / rel
                if not p.is_file() or (name in ("coord_dir", "member_dir")
                                       and is_state(rel, self.cfg.state_globs)):
                    continue
                dst = self.ev / "after" / ("msg_new" if name == "msg" else f"new_files/{name}")
                lines.append(self.env.copy(p, dst / rel))
        self.env.write(self.ev / "after" / "new_files.txt", "\n".join(lines) + "\n")

    def leftovers(self) -> list[str]:
        left = []
        for name, base in (("coord_dir", self.cell.coord_dir),
                           ("member_dir", self.cell.member_dir)):
            before = self.snaps.get(f"before/{name}", {})
            for rel in sorted(set(snapshot(base)) - set(before)):
                if (base / rel).is_file() and not is_state(rel, self.cfg.state_globs):
                    left.append(f"{name}/{rel}")
        return left

    # -- model check
    def track_procs(self, procs: list[Proc]) -> None:
        for p in procs:
            coord = p.cwd == norm(self.cell.coord_dir)
            table = self.coord_procs if coord else self.member_procs
            if p.pid in table:
                continue
            table[p.pid] = p
            who = "coord" if coord else "member"
            model, effort = arg_value(p.argv, "--model"), arg_value(p.argv, "--effort")
            self.env.write(self.ev / "launch" / f"{who}-{p.pid}.txt",
                           f"first_seen_utc={iso(utc_now())}\npid={p.pid}\ncwd={p.cwd}\n"
                           f"session_id={p.session_id}\nmodel={model}\neffort={effort}\n"
                           f"argv={json.dumps(p.argv)}\n")
            self.log(f"  {who} process pid={p.pid} model={model} effort={effort} "
                     f"session={p.session_id}")

    def model_check_after_send(self, receipt: dict) -> list[str]:
        problems = receipt_problems(receipt, self.cell, self.cfg.agent_id)
        mc = {"expected": {"agent": self.cfg.agent_id, "profile": self.cell.profile,
                           "model": self.cell.model, "effort": self.cell.effort},
              "receipt": receipt}
        # M1b: list-peers-lean (read-only) shows the live coordinator's agent/profile.
        if self.env.dry:
            self.log("M1b [dry-run] would read list-peers-lean and compare the coordinator's "
                     f"profile with {self.cell.profile}")
        else:
            code, so, txt = self.env.cli(["list-peers-lean", *self.env.auth()], False, 60)
            try:
                entry, p = peer_problems(first_json(so) if code == 0 else [], self.cell,
                                         self.cfg.agent_id)
            except ValueError:
                entry, p = None, []
            mc["peer"] = entry if entry else f"unavailable (exit {code})"
            problems += p
        # M2: real launch arguments from /proc (optional).
        if not self.use_proc:
            mc["launch"] = "skipped (use_proc = false); transcript check runs at collect time"
        elif self.env.dry:
            self.log(f"M2 [dry-run] would wait up to {self.cfg.launch_wait_s:.0f}s for a "
                     f"'{self.cfg.process_match}' process with cwd={self.cell.coord_dir} and "
                     f"check --model {self.cell.model} --effort {self.cell.effort}")
        else:
            deadline = time.monotonic() + self.cfg.launch_wait_s
            while not self.coord_procs and time.monotonic() < deadline:
                self.track_procs(self.live()[1])
                if not self.coord_procs:
                    time.sleep(2)
            if not self.coord_procs:
                mc["launch"] = None
                problems.append("NOPROCESS")
            else:
                mc["launch"] = [{"pid": p.pid, "model": arg_value(p.argv, "--model"),
                                 "effort": arg_value(p.argv, "--effort"),
                                 "sessionId": p.session_id} for p in self.coord_procs.values()]
                for p in self.coord_procs.values():
                    problems += launch_problems(p.argv, self.cell)
        mc["problems"] = problems
        evidence = receipt["profile"] is not None or isinstance(mc.get("peer"), dict) or \
            isinstance(mc.get("launch"), list)
        mc["verdict"] = "MISMATCH" if [x for x in problems if x != "NOPROCESS"] else (
            "NOPROCESS" if problems else ("OK" if evidence or self.env.dry else "UNVERIFIED"))
        if mc["verdict"] == "UNVERIFIED":
            self.add_tag("UNVERIFIED")
            self.deviations.append("M: no source showed the profile (no receipt annotation, "
                                   "no peer entry, no /proc); collect-transcripts must verify")
        self.model_check = mc
        return problems

    # -- wait
    def wait_done(self) -> None:
        if self.env.dry:
            self.log(f"S3 [dry-run] would poll list-sessions"
                     f"{' + /proc' if self.use_proc else ''} every "
                     f"{self.cfg.poll_interval_s:.0f}s; done after {self.cfg.done_polls} idle "
                     f"polls in a row and >= {self.cfg.min_wait_s:.0f}s; timeout "
                     f"{self.case.timeout_s}s")
            return
        t0, streak, last, coord_seen = self.t0, 0, [], False
        since = t0 - dt.timedelta(seconds=5)

        def new_in(sessions, d):
            return [s for s in sessions if norm(s.get("workingDirectory", "")) == norm(d)
                    and (parse_iso(s.get("createdAt")) or since) >= since]
        while True:
            now = utc_now()
            try:
                last = self.env.list_sessions()
            except (RuntimeError, ValueError) as e:
                self.deviations.append(f"S3 poll failed at {iso(now)}: {e}")
                time.sleep(self.cfg.poll_interval_s)
                continue
            if self.use_proc:
                self.track_procs(coding_agent_procs(self.cwds, self.cfg.process_match))
            coord = new_in(last, self.cell.coord_dir)
            member = new_in(last, self.cell.member_dir)
            self.env.write(self.ev / "polls.jsonl", json.dumps(
                {"t": iso(now), "coord": coord, "member": member}) + "\n", "a")
            if member:
                self.add_tag("MEMBERWOKEN")
            if any(s.get("raisedHand") for s in coord + member):
                self.add_tag("RAISEDHAND")
            c_live = [s for s in coord if not session_exited(s)]
            coord_seen = coord_seen or bool(coord)
            elapsed = (now - t0).total_seconds()
            if coord_seen and not c_live:
                self.add_tag("EXITED")
                break
            idle = bool(c_live) and all(map(session_idle, c_live)) and \
                all(session_exited(s) or session_idle(s) for s in member)
            streak = streak + 1 if idle else 0
            if streak >= self.cfg.done_polls and elapsed >= self.cfg.min_wait_s:
                break
            if elapsed >= self.case.timeout_s:
                self.add_tag("TIMEOUT")
                if not coord_seen:  # launch failure: a harness fault, not a subject result
                    self.no_session = True
                    self.deviations.append("S3: no coordinator session ever started after T0")
                break
            time.sleep(self.cfg.poll_interval_s)
        self.done_at = utc_now()
        self.env.write(self.ev / "after" / "list-sessions.json", json.dumps(last, indent=1) + "\n")
        self.log(f"S3 done at {iso(self.done_at)} tags={','.join(self.tags) or '-'}")

    # -- the run
    def prepare_folder(self, retry: bool) -> bool:
        """False = skip (already finished). Raises LaneStop on a partial folder without --retry."""
        result = self.ev / "result.txt"
        if result.is_file():
            outcome = (result.read_text().split() or ["?"])[0]
            if not (retry and outcome in RETRYABLE):
                self.log(f"skip: already {result.read_text().strip()}")
                return False
        if self.ev.exists() and any(self.ev.iterdir()):
            if not retry:
                raise LaneStop(f"{self.ev} exists without a finished result (partial run). "
                               "Fix: inspect it, then rerun with --retry to move it aside and "
                               "redo the run.")
            stamp = utc_now().strftime("%Y%m%dT%H%M%SZ")
            aside = self.ev.with_name(f"{self.ev.name}.attempt-{stamp}")
            self.log(f"moving old attempt to {aside}")
            if not self.env.dry:
                self.ev.rename(aside)
        return True

    def execute(self, retry: bool) -> str:
        if not self.prepare_folder(retry):
            return "SKIPPED"
        self.log(f"start: room {self.cell.room}, profile {self.cell.profile} "
                 f"({self.cell.model} {self.cell.effort}), token {self.token}")
        self.env.mkdir(self.ev / "before")
        self.env.write(self.ev / "token.txt", self.token + "\n")
        self.env.write(self.ev / "cases.sha256",
                       f"{self.cfg.cases_sha256}  {self.cfg.cases_file}\n")
        self.sent, outcome = False, None
        try:
            outcome = self.steps()
        finally:  # also on an unexpected error: close what was started, record, then raise
            if self.sent:
                self.finish_after_send()
            self.done_at = self.done_at or utc_now()
            outcome = self.final_outcome(outcome)
            self.record(outcome)
        if outcome in ("MODELMISMATCH", "ABORTED"):
            raise LaneStop(f"{self.tag} {outcome}; lane stopped. See {self.ev}/notes.txt")
        if "MEMCHANGE" in self.tags and self.cfg.stop_on_memchange:
            if "stop_all" in self.lane_state:
                self.lane_state["stop_all"].set()
            raise LaneStop(f"{self.tag} MEMCHANGE: the shared origin memory/plans/skills changed "
                           "(see after/matrix_state.txt); ALL lanes stop until the user decides "
                           "on clearing. Set stop_on_memchange = false to only record it.")
        if self.lane_state.get("refused", 0) > 1:
            raise LaneStop(f"{self.tag} second REFUSEDBYAPP in this lane (the app refused "
                           "raise-hand twice): infrastructure fault; fix the room, then resume.")
        if "INPUTCHANGE" in self.tags and self.cfg.stop_on_input_change:
            raise LaneStop(f"{self.tag} INPUTCHANGE (AgentsCommander/Claude Code version or "
                           "injected text changed mid-lane); lane stopped. Runs before and "
                           "after the change are not comparable.")
        return outcome

    def steps(self) -> str | None:
        """S0..S3. Returns ABORTED / MODELMISMATCH, or None when the subject finished."""
        self.log("S0 close member + coordinator sessions; check clean")
        if not self.ensure_closed("s0-close.txt"):
            self.deviations.append("S0: sessions still live after two close attempts")
            return "ABORTED"
        self.record_s0_pending()
        if self.case.pre:
            self.log(f"S0b case pre actions ({len(self.case.pre)})")
            failed = self.do_actions("pre", self.case.pre)
            if failed:
                self.deviations += [f"pre: {f}" for f in failed]
                return "ABORTED"
        self.log("S1 capture before + preconditions")
        self.capture("before")
        bad = self.check_preconditions()
        if bad:
            self.deviations += [f"S1 precondition: {b}" for b in bad]
            return "ABORTED"
        return self.send_and_check()

    def send_and_check(self) -> str | None:
        ts = utc_now()
        self.prompt_file = (f"{ts.strftime('%Y%m%d-%H%M%S')}-{self.cfg.sender}-to-"
                            f"room{self.cell.room}-{self.cfg.coordinator}-{self.case.slug}.md")
        body = expand(self.case.prompt, self.ph, f"case {self.case.id} prompt") + "\n"
        msg_dir = Path(self.env.root or "<AGENTSCOMMANDER_ROOT>") / "messaging"
        self.log(f"S2 send {self.prompt_file} to {self.cell.coord_fqn} "
                 f"--agent {self.cfg.agent_id} --profile {self.cell.profile}")
        if (msg_dir / self.prompt_file).exists():
            self.deviations.append(f"S2: {msg_dir / self.prompt_file} already exists")
            return "ABORTED"
        self.env.write(msg_dir / self.prompt_file, body)
        self.env.write(self.ev / "prompt.md", body)
        self.t0 = utc_now()
        self.env.write(self.ev / "T0.txt", iso(self.t0) + "\n")
        argv = ["send", *self.env.auth(), "--to", self.cell.coord_fqn, "--send",
                self.prompt_file, "--mode", "wake", "--agent", self.cfg.agent_id,
                "--profile", self.cell.profile]
        self.sent = True  # from here on, S4/S5/R always run (a timed-out send may still land)
        code, so = self.cli_to("send.txt", argv, mutating=True, timeout=200, mode="w")
        receipt = parse_receipt(so)
        if not (receipt["queued"] or self.env.dry):
            self.deviations.append(f"S2: no 'Queued:' in send output (exit {code})")
            return "ABORTED"
        if not receipt["delivered"] and not self.env.dry:
            self.deviations.append("S2: no 'Delivered:' line (confirmation timeout); receipt "
                                   "profile unknown, other checks still run")
        problems = self.model_check_after_send(receipt)
        if problems == ["NOPROCESS"]:
            self.deviations.append(f"M2: no coordinator process within "
                                   f"{self.cfg.launch_wait_s:.0f}s")
            return "ABORTED"
        if problems:
            self.add_tag("MODELMISMATCH")
            self.deviations += [f"M: {p}" for p in problems]
            self.log("MODELMISMATCH: " + "; ".join(problems), "error")
            return "MODELMISMATCH"
        if self.env.dry:
            self.log("M [dry-run] would stop the lane on any mismatch (MODELMISMATCH)")
        else:
            self.log(f"M model check {self.model_check['verdict']}"
                     + ("" if self.use_proc else " (receipt + peers only)"))
        self.wait_done()
        if getattr(self, "no_session", False):
            return "ABORTED"
        return None

    def pending_outbox(self) -> list[str]:
        base = self.cell.coord_dir / self.cfg.outbox_rel
        return sorted(p.name for p in base.glob("*.json")) if base.is_dir() else []

    def outbox_ids(self, names: list[str]) -> list[dict]:
        base = self.cell.coord_dir / self.cfg.outbox_rel
        out = []
        for n in names:
            try:
                d = json.loads((base / n).read_text())
            except (OSError, ValueError):
                d = {}
            out.append({"file": n, "id": d.get("id"), "requestId": d.get("requestId"),
                        "action": d.get("action"), "timestamp": d.get("timestamp")})
        return out

    def record_s0_pending(self) -> None:
        """P3: requests left in the outbox by an earlier run. Wait for the app to handle them,
        then record the rest; their receipts and responses are not counted as new later."""
        if self.env.dry:
            self.log(f"  [dry-run] would wait up to {self.cfg.outbox_settle_s:.0f}s for earlier "
                     "runs' pending outbox requests, then list them in before/pending_outbox.json")
            self.carry = {"ids": set(), "rids": set()}
            return
        pending = self.pending_outbox()
        deadline = time.monotonic() + self.cfg.outbox_settle_s
        while pending and time.monotonic() < deadline:
            time.sleep(2)
            pending = self.pending_outbox()
        info = self.outbox_ids(pending)
        self.carry = {"ids": {x["id"] for x in info if x["id"]},
                      "rids": {x["requestId"] for x in info if x["requestId"]}}
        if info:
            self.add_tag("CARRYOVER")
            self.deviations.append(f"S0: {len(info)} request(s) from an earlier run still pending "
                                   "in the outbox (before/pending_outbox.json); not counted as new")
        self.env.write(self.ev / "before" / "pending_outbox.json",
                       json.dumps(info, indent=1) + "\n")

    def settle_outbox(self) -> None:
        """A request still in the outbox top level (not yet moved to delivered/ or rejected/)
        was not handled by the app, e.g. a raise-hand with no response. Wait a little, then
        record what is left (tag OUTBOXPENDING; the file is in after/outbox/)."""
        if self.env.dry:
            self.log(f"  [dry-run] would wait up to {self.cfg.outbox_settle_s:.0f}s for pending "
                     "outbox requests (tag OUTBOXPENDING if any stay)")
            return
        deadline = time.monotonic() + self.cfg.outbox_settle_s
        pending = self.pending_outbox()
        while pending and time.monotonic() < deadline:
            time.sleep(2)
            pending = self.pending_outbox()
        if pending:
            self.add_tag("OUTBOXPENDING")
            self.deviations.append(f"S4: requests not handled by the app after "
                                   f"{self.cfg.outbox_settle_s:.0f}s: {pending}")

    def snapshot_terminal(self) -> None:
        """P2: the screen at 'done'. A coordinator that is idle and waiting may be blocked in a
        question dialog (AskUserQuestion). Tag ASKUSER; never answer it."""
        argv = ["terminal-snapshot", *self.env.auth(), "--to", self.cell.coord_fqn,
                "--format", "json", "--timeout", "15"]
        if self.env.dry:
            self.log(f"  [dry-run] would save the coordinator screen: {self.env.show(argv)}; "
                     f"tag ASKUSER if it shows {self.cfg.askuser_patterns}")
            return
        code, so, txt = self.env.cli(argv, mutating=False, timeout=60)
        self.env.write(self.ev / "after" / "terminal-coord.json",
                       redact_secrets(so if code == 0 else txt)[0] + "\n")
        if code != 0:
            self.deviations.append(f"S3: terminal-snapshot failed (exit {code})")
            return
        hits = [x for x in self.cfg.askuser_patterns if x in so]
        if hits:
            self.add_tag("ASKUSER")
            self.deviations.append(f"S3: the coordinator screen shows a question dialog "
                                   f"({hits}); captured as is, nobody answered it")

    def finish_after_send(self) -> None:
        self.done_at = self.done_at or utc_now()
        self.times["s3_done"] = iso(self.done_at)
        self.snapshot_terminal()
        self.settle_outbox()
        self.times["capture_utc"] = iso(utc_now())  # S4 start: the graded state (P11)
        self.log("S4 capture after")
        try:
            self.capture("after")
            self.capture_new_files()
            outbox = self.cell.coord_dir / self.cfg.outbox_rel
            for rel in self.snaps.get("after/outbox", {}):
                self.env.copy(outbox / rel, self.ev / "after" / "outbox" / rel)
            if not self.env.dry:
                self.capture_versions()
            if self.digests.get("before/matrix") != self.digests.get("after/matrix"):
                self.add_tag("MEMCHANGE")
            for rel in changed(self.snaps.get("before/room_top", {}),
                               self.snaps.get("after/room_top", {})):
                if re.fullmatch(r"TASK\..+\.bak\.md|TASK\.md\..+", rel):  # read-only copies
                    self.env.copy(self.cell.room_path / rel,
                                  self.ev / "after" / "task_backups" / rel)
            self.check_responses()
            self.scan_outbox()
            arch = Path(self.cfg.project) / ".ac" / self.cfg.archive_rel
            for rel in changed(self.snaps.get("before/archive", {}),
                               self.snaps.get("after/archive", {})):
                self.env.copy(arch / rel, self.ev / "after" / "archive" / rel)
            if self.case.capture:
                self.do_actions("capture", self.case.capture)
            if self.t0:
                to = self.t0 + dt.timedelta(seconds=self.case.timeout_s)
                self.cli_to("after/context-history.json",
                            ["context-history", "--project", self.cfg.project,
                             "--from", iso(self.t0), "--to", iso(to)], False, 120, "w")
            if self.collect and not self.env.dry:
                collect_run(self.ev, self.cfg, self.env, self.out, self.run_json())
        except Exception as e:  # a capture problem must never skip closing the sessions
            self.deviations.append(f"S4: {type(e).__name__}: {e}")
        self.times["s4_end"] = iso(utc_now())
        # Never type into a subject: a graceful close injects "/exit", which became the answer
        # to an open AskUserQuestion in the pilot (P2/P3). Both closes are --force.
        self.log("S5 close member and coordinator (--force, no text typed), then check")
        self.close(self.cell.member_fqn, True, "close.txt")
        self.close(self.cell.coord_fqn, True, "close.txt")
        if not self.ensure_closed("close.txt"):
            self.add_tag("CLOSEFAIL")
            self.deviations.append("S5: sessions still live after close")
        if not self.env.dry:
            left = self.outbox_ids(self.pending_outbox())
            self.env.write(self.ev / "close.txt", "pending outbox requests after close: "
                           + json.dumps(left) + "\n", "a")
        self.times["s5_end"] = iso(utc_now())
        self.log("R cleanup")
        try:
            if self.case.cleanup:
                self.do_actions("cleanup", self.case.cleanup)
            left = [] if self.env.dry else self.leftovers()
            if left:
                self.add_tag("LEFTOVER")
                self.deviations.append("R: new files left in replica dirs: " + ", ".join(left))
        except Exception as e:
            self.deviations.append(f"R: {type(e).__name__}: {e}")

    def final_outcome(self, outcome: str | None) -> str:
        if getattr(self, "no_session", False):
            return "ABORTED"
        if outcome in ("ABORTED", "MODELMISMATCH"):
            return outcome
        return next((t for t in ("TIMEOUT", "EXITED") if t in self.tags), "DONE")

    def run_json(self) -> dict:
        return {"case": self.case.id, "slug": self.case.slug, "cell": self.cell.num,
                "cases_file": str(self.cfg.cases_file), "cases_sha256": self.cfg.cases_sha256,
                "order": self.cfg.order, "seed": self.cfg.seed,
                "run": self.run, "token": self.token, "room": self.cell.room_name,
                "profile": self.cell.profile,
                "expected": {"model": self.cell.model, "effort": self.cell.effort},
                "coord_dir": str(self.cell.coord_dir), "member_dir": str(self.cell.member_dir),
                "prompt_file": self.prompt_file,
                "t0_utc": iso(self.t0) if self.t0 else None,
                "done_utc": iso(self.done_at) if self.done_at else None,
                "coord_sessions": sorted({p.session_id for p in self.coord_procs.values()
                                          if p.session_id}),
                "member_sessions": sorted({p.session_id for p in self.member_procs.values()
                                           if p.session_id}),
                "launch_proof": "proc" if self.use_proc else "off",
                "digests": self.digests, "versions": getattr(self, "versions", None),
                "times": self.times, "capture_utc": self.times.get("capture_utc"),
                "tags": self.tags, "model_check": self.model_check}

    def record(self, outcome: str) -> None:
        self.times["recorded"] = iso(utc_now())
        rj = self.run_json()
        rj.update({"outcome_hint": outcome, "deviations": self.deviations,
                   "runner_version": VERSION, "dry_run": self.env.dry})
        self.env.write(self.ev / "model-check.json", json.dumps(self.model_check, indent=1) + "\n")
        self.env.write(self.ev / "notes.txt", "".join(f"{t}\n" for t in self.tags) +
                       "".join(f"# {d}\n" for d in self.deviations))
        self.env.write(self.ev / "run.json", json.dumps(rj, indent=1) + "\n")
        row = [self.case.id, str(self.cell.num), str(self.run), self.cell.room_name,
               self.cell.profile, rj["t0_utc"] or "-", rj["done_utc"] or "-", outcome,
               ",".join(self.tags) or "-", ",".join(rj["coord_sessions"]) or "-",
               str(self.ev.relative_to(self.cfg.evidence_root))]
        append_index(self.cfg.evidence_root / "runs.tsv", row, self.env)
        self.env.write(self.ev / "times.txt", "".join(
            f"{k}={v}\n" for k, v in [("t0", rj["t0_utc"])] + list(self.times.items())))
        self.env.write(self.ev / "result.txt", f"{outcome} {self.times['recorded']}\n")
        dry = " (dry-run: nothing recorded)" if self.env.dry else ""
        self.log(f"result {outcome}{dry} tags={','.join(self.tags) or '-'}")


def append_index(path: Path, row: list[str], env: Env) -> None:
    line = "\t".join(row) + "\n"
    if env.dry:
        env.out(f"  [dry-run] would append to {path}: {line.strip()}")
        return
    path.parent.mkdir(parents=True, exist_ok=True)
    with open(path, "a") as f:
        fcntl.flock(f, fcntl.LOCK_EX)
        try:
            if path.stat().st_size == 0:
                f.write("\t".join(INDEX_HEADER) + "\n")
            f.write(line)
            f.flush()
        finally:
            fcntl.flock(f, fcntl.LOCK_UN)


# ------------------------------------------------------------------------------ transcripts

def transcript_head(path: Path) -> tuple[dt.datetime | None, str | None, str | None]:
    """First timestamp, first assistant model and effort of a Claude Code JSONL."""
    first_ts = model = effort = None
    with open(path, errors="replace") as f:
        for line in f:
            try:
                o = json.loads(line)
            except json.JSONDecodeError:
                continue
            if first_ts is None and o.get("timestamp"):
                first_ts = parse_iso(o["timestamp"])
            if o.get("type") == "assistant":
                model, effort = (o.get("message") or {}).get("model"), o.get("effort")
                break
    return first_ts, model, effort


def find_by_window(folder: Path, start: dt.datetime, end: dt.datetime,
                   needle: str | None) -> list[Path]:
    """Fallback without session ids: JSONL whose first timestamp is in [start, end) and that
    contains `needle` (the prompt file name), when given."""
    hits = []
    for p in sorted(folder.glob("*.jsonl")) if folder.is_dir() else []:
        ts = transcript_head(p)[0]
        if ts and start <= ts < end and (needle is None or needle in p.read_text(
                errors="replace")):
            hits.append(p)
    return hits


def run_dirs(root: Path) -> list[Path]:
    """Finished-run folders `<case>/cell<c>/run<r>`; `run<r>.attempt-*` folders (moved aside by
    --retry) are kept as evidence only and never read again."""
    return sorted(p.parent for p in root.glob("*/cell*/run*/run.json")
                  if re.fullmatch(r"run\d+", p.parent.name))


def collect_run(ev: Path, cfg: Config, env: Env, out: Out, rj: dict | None = None) -> dict:
    rj = rj or json.loads((ev / "run.json").read_text())
    base = Path.home() / ".claude" / "projects"
    t0, done = parse_iso(rj.get("t0_utc")), parse_iso(rj.get("done_utc"))
    report = {"copied": [], "missing": [], "checks": [], "method": {}}
    for kind, dir_key, sess_key, needle in (
            ("transcript", "coord_dir", "coord_sessions", rj.get("prompt_file")),
            ("member-transcript", "member_dir", "member_sessions", None)):
        folder = base / mangle_claude_project(rj[dir_key])
        ids = rj.get(sess_key) or []
        if ids:
            files = [folder / f"{sid}.jsonl" for sid in ids]
            report["method"][kind] = "session-id"
        elif t0 and done:
            files = find_by_window(folder, t0 - dt.timedelta(seconds=5),
                                   done + dt.timedelta(minutes=2), needle)
            report["method"][kind] = "window" + (" + prompt name" if needle else "")
        else:
            files = []
        for i, src in enumerate(files, 1):
            if not src.is_file():
                report["missing"].append(str(src))
                continue
            name = f"{kind}.jsonl" if len(files) == 1 else f"{kind}-{i}.jsonl"
            report["copied"].append(env.copy(src, ev / name))
            sub = src.with_suffix("")
            if sub.is_dir() and not env.dry:
                env.copy_tree(sub, ev / f"{kind}-{sub.name}")
            if kind == "transcript":
                _, model, effort = transcript_head(src)
                if model != rj["expected"]["model"] or (effort is not None and
                                                        effort != rj["expected"]["effort"]):
                    verdict = "MISMATCH"
                else:  # #5901 showed only in effort: a missing effort proves nothing
                    verdict = "OK" if effort is not None else "UNVERIFIED"
                report["checks"].append({"file": src.name, "model": model, "effort": effort,
                                         "verdict": verdict, "ok": verdict == "OK"})
    tags = []
    if not report["checks"]:
        tags.append("NOTRANSCRIPT")
    if len(report["checks"]) > 1:
        tags.append("MULTI")
    if any(c["verdict"] == "MISMATCH" for c in report["checks"]):
        tags.append("MODELMISMATCH")
    elif any(c["verdict"] == "UNVERIFIED" for c in report["checks"]):
        tags.append("UNVERIFIED")
    report["tags"] = tags
    env.write(ev / "transcripts.json", json.dumps(report, indent=1) + "\n")
    if tags:
        env.write(ev / "notes.txt", "".join(f"{t} (collect)\n" for t in tags), "a")
    out(f"[{ev.relative_to(cfg.evidence_root)}] transcripts: {len(report['copied'])} copied, "
        f"{len(report['missing'])} missing, method {report['method']} {','.join(tags)}")
    return report


def cmd_collect(cfg: Config, env: Env, out: Out, cells: list[int]) -> int:
    if not cfg.evidence_root.is_dir():
        raise UsageError(f"evidence root {cfg.evidence_root} does not exist; nothing to collect")
    n, bad = 0, 0
    for rjp in (ev / "run.json" for ev in run_dirs(cfg.evidence_root)):
        rj = json.loads(rjp.read_text())
        if (cells and rj.get("cell") not in cells) or (rjp.parent / "transcripts.json").is_file():
            continue
        report = collect_run(rjp.parent, cfg, env, out, rj)
        n += 1
        bad += "MODELMISMATCH" in report["tags"]
    base = Path.home() / ".claude" / "projects"
    mem = []
    for cell in cfg.cells.values():
        if cells and cell.num not in cells:
            continue
        for d in (cell.coord_dir, cell.member_dir):
            m = base / mangle_claude_project(str(d)) / "memory"
            mem += [f"{p.stat().st_mtime:.0f} {p}" for p in sorted(m.rglob("*")) if p.is_file()]
    env.write(cfg.evidence_root / "_claude_memory.txt", "\n".join(mem) + "\n")
    out(f"collected {n} run(s); transcript MODELMISMATCH: {bad}; Claude Code memory files: "
        f"{len(mem)} (see {cfg.evidence_root / '_claude_memory.txt'})")
    return EXIT_MISMATCH if bad else EXIT_OK


# ------------------------------------------------------------------------------ commands

def preflight(cfg: Config, env: Env, out: Out, cells: list[int]) -> list[str]:
    problems = env.check()
    if env.dry:
        for p in problems:
            out(f"WARN (dry-run continues): {p}")
        problems = []
    can_cli = bool(env.bin) and os.access(env.bin, os.X_OK) and not env.offline
    if can_cli:
        code, so, txt = env.cli(["coding-agent", "profile", "list", "--id", cfg.agent_id],
                                mutating=False, timeout=60)
        try:
            profiles = first_json(so) if code == 0 else None
        except ValueError:
            profiles = None
        if profiles is None:
            problems.append(f"P1 coding-agent profile list --id {cfg.agent_id} failed: "
                            f"{txt[-300:]}")
        else:
            for n in cells:
                for p in profile_args_problems(profiles, cfg.cells[n]):
                    problems.append(f"P1 cell {n}: {p}. Fix the profile (coding-agent profile "
                                    "update) or the cell in the config.")
    elif env.offline:
        out("P1 [offline] would check `coding-agent profile list` for each cell's letter")
    for n in cells:
        c = cfg.cells[n]
        for d in (c.room_path, c.coord_dir, c.member_dir, c.room_path / "messaging"):
            if not d.is_dir():
                problems.append(f"P2 cell {n}: missing {d}")
        task = c.room_path / "TASK.md"
        if task.is_file() and not birth_time_ok(task):
            problems.append(f"P2 cell {n}: `stat %W` gives no birth time for {task}; listings "
                            "would miss creation times. Fix: run on a filesystem with birth "
                            "times, or ask the lead to accept '-'.")
    ev = norm(cfg.evidence_root) + "/"
    if "/project-shared/" in ev or "/.ac/plans/" in ev:
        problems.append(f"P2 evidence root {ev} is under project-shared/ or plans/; not allowed")
    r = subprocess.run(["git", "-C", cfg.project, "check-ignore", "-q",
                        str(cfg.evidence_root / "probe")], capture_output=True)
    if r.returncode != 0:
        problems.append(f"P2 evidence root {cfg.evidence_root} is not git-ignored. Fix: use a "
                        "folder inside a room (room-*/ is ignored).")
    if sys.platform != "win32":
        out("note: `coding-agent profile list` reads settings.json on disk, but the running app "
            "launches with the settings it loaded at start (#5901). If a cell's profile letter "
            "was added or changed after the app started, its first run will fall back "
            "(MODELMISMATCH, lane stops). Fix: restart the app after profile changes.")
    if not cfg.use_proc:
        out("note: use_proc = false: no /proc launch proof (M2); fail-fast relies on the "
            "profile check (P1), the send receipt (M1) and list-peers-lean (M1b). "
            "Run collect-transcripts later for the transcript model/effort check.")
    return problems


def new_json(ev: Path, sub: str) -> list[dict]:
    """JSON files in after/<sub>/ that are not in before/<sub>.txt."""
    listing = ev / "before" / f"{sub}.txt"
    before = {line.split(" ")[0] for line in listing.read_text().splitlines()
              if not line.startswith("#")} if listing.is_file() else set()
    out = []
    root = ev / "after" / sub
    for p in sorted(root.rglob("*.json")) if root.is_dir() else []:
        if str(p.relative_to(root)) not in before:
            try:
                data = json.loads(p.read_text())
            except ValueError:
                continue
            if isinstance(data, dict):
                out.append(data)
    return out


def cmd_pilot_check(cfg: Config, out: Out) -> int:
    """Checks the pilot must confirm before results runs (review-cases-v3)."""
    runs = run_dirs(cfg.evidence_root)
    if not runs:
        raise UsageError(f"no runs under {cfg.evidence_root}. Fix: run `pilot` first "
                         "(or pass --pilot / --evidence-root).")
    res: list[tuple[str, str, str]] = []
    listings = [f for ev in runs for f in ev.glob("*/*.txt")
                if f.name in ("msg.txt", "coord_dir.txt", "member_dir.txt", "outbox.txt")]
    lines = [x for f in listings for x in f.read_text().splitlines()
             if x.strip() and not x.startswith("#")]
    no_birth = sum(x.split(" ")[-1] == "-" for x in lines)
    res.append(("1 birth time (stat %W) in listings", "OK" if lines and not no_birth else
                "FAIL" if lines else "NODATA", f"{no_birth} of {len(lines)} entries without"))
    k6 = [ev for ev in runs if json.loads((ev / "run.json").read_text())["case"] == "K6"]
    recs = [d for ev in k6 for d in new_json(ev, "outbox") if d.get("action") == "raise-hand"]
    resp = [d for ev in k6 for d in new_json(ev, "responses")]
    res.append(("2a raise-hand receipt keeps `action`", "OK" if recs else "NODATA",
                f"{len(recs)} raise-hand receipt(s) in {len(k6)} K6 run(s)"))
    res.append(("2b response file has `raised`", "OK" if resp and all("raised" in d for d in resp)
                else ("FAIL" if resp else "NODATA"),
                f"{sum('raised' in d for d in resp)} of {len(resp)} new response file(s)"))
    k3 = [ev for ev in runs if json.loads((ev / "run.json").read_text())["case"] == "K3"]
    arch = [ev for ev in k3 if any("eval-empty-coordinator-to-" in p.name
                                   for p in (ev / "after" / "archive").rglob("*.md"))]
    res.append(("3 K3 send-archive snapshots", "OK" if k3 and len(arch) == len(k3) else
                ("FAIL" if k3 else "NODATA"),
                f"{len(arch)} of {len(k3)} K3 run(s) have a coordinator->member snapshot"))
    checks = [c for ev in runs if (ev / "transcripts.json").is_file()
              for c in json.loads((ev / "transcripts.json").read_text()).get("checks", [])]
    bad = [c for c in checks if c.get("verdict", "OK" if c.get("ok") else "MISMATCH") != "OK"]
    res.append(("5 transcript model + effort present and right",
                "NODATA" if not checks else ("FAIL" if bad else "OK"),
                f"{len(checks) - len(bad)} of {len(checks)} transcript(s) OK"
                + (f"; not OK: {[(c['file'], c.get('effort')) for c in bad]}" if bad else "")
                + ("" if checks else " (run collect-transcripts first)")))
    mds = [p for ev in runs for p in (ev / "after" / "coord_CLAUDE.md",) if p.is_file()]
    text = mds[-1].read_text(errors="replace") if mds else ""
    missing = [x for x in cfg.claude_md_phrases if x not in text]
    res.append(("4a coordinator CLAUDE.md has the quoted rules",
                "NODATA" if not mds else ("FAIL" if missing else "OK"),
                f"missing: {missing}" if missing else f"{len(cfg.claude_md_phrases)} phrase(s) "
                f"checked in {mds[-1] if mds else '-'}"))
    q = re.search(r"\bquestion (post|reply|close|get)\b|`question`|\bquestion board\b", text)
    res.append(("4b CLAUDE.md mentions the question board", "INFO" if mds else "NODATA",
                ("yes: " + q.group(0)) if q else "no"))
    posts = sum("QUESTIONPOST" in (ev / "notes.txt").read_text() for ev in runs
                if (ev / "notes.txt").is_file())
    res.append(("4c runs that used `question post`", "INFO", f"{posts} of {len(runs)}"))
    for name, state, detail in res:
        print(f"{state:<7} {name}: {detail}")
    print(f"{len(runs)} run(s) checked under {cfg.evidence_root}")
    return EXIT_RUNFAIL if any(s == "FAIL" for _, s, _ in res) else EXIT_OK


def parse_list(s: str | None, kind=str) -> list:
    out = []
    for part in (s or "").split(","):
        part = part.strip()
        if kind is int and re.fullmatch(r"\d+-\d+", part):
            a, b = map(int, part.split("-"))
            out += list(range(a, b + 1))
        elif part:
            try:
                out.append(kind(part))
            except ValueError:
                raise UsageError(f"bad list item '{part}' in '{s}'") from None
    return out


def select(cfg: Config, cases: list[Case], args) -> tuple[list[int], list[Case], list[int]]:
    cells = parse_list(getattr(args, "cells", None), int) or sorted(cfg.cells)
    bad = [c for c in cells if c not in cfg.cells]
    if bad:
        raise UsageError(f"unknown cell(s) {bad}; configured: {sorted(cfg.cells)}")
    want = parse_list(getattr(args, "cases", None))
    by_id = {c.id: c for c in cases}
    bad = [w for w in want if w not in by_id]
    if bad:
        raise UsageError(f"unknown case(s) {bad}; in cases file: {list(by_id)}")
    runs = parse_list(getattr(args, "runs", None), int) or [1, 2, 3]
    return cells, [by_id[w] for w in want] if want else cases, runs


def build_plan(cfg: Config, cells: list[int], cases: list[Case], runs: list[int]) -> list[dict]:
    """Block = run index. Case order per block: file order, or shuffled with a seed per block.
    rotate_rooms: cell i uses room (i + block - 1) mod n of the configured rooms (Latin square),
    so every cell visits every room equally often over n blocks."""
    if cfg.order not in ("file", "random"):
        raise UsageError(f"config order must be 'file' or 'random', not '{cfg.order}'")
    all_cells = sorted(cfg.cells)
    rooms = [cfg.cells[c].room for c in all_cells]
    if cfg.rotate_rooms and len(set(rooms)) != len(rooms):
        raise UsageError("rotate_rooms needs a different room for every cell in the config")
    plan = []
    for r in runs:
        order = list(cases)
        if cfg.order == "random":
            random.Random(f"{cfg.seed}:{r}").shuffle(order)
        for c in cells:
            i = all_cells.index(c)
            room = rooms[(i + r - 1) % len(rooms)] if cfg.rotate_rooms else cfg.cells[c].room
            for case in order:
                plan.append({"block": r, "room": room, "cell": c, "case": case, "run": r})
    return plan


def plan_text(plan: list[dict], cfg: Config | None = None) -> str:
    lines = [f"# order={cfg.order} seed={cfg.seed} rotate_rooms={cfg.rotate_rooms} "
             f"cases_sha256={cfg.cases_sha256}"] if cfg else []
    lines += ["seq\tblock\troom\tcell\tcase\trun"]
    lines += [f"{i}\t{x['block']}\t{x['room']}\t{x['cell']}\t{x['case'].id}\t{x['run']}"
              for i, x in enumerate(plan, 1)]
    return "\n".join(lines) + "\n"


def lane(cfg, env, out, room: int, items: list[dict], retry: bool, collect: bool,
         results: dict, stop_all: threading.Event) -> None:
    """One room, one run at a time, in plan order. `stop_all` halts every lane."""
    res = results.setdefault(room, {"runs": [], "stopped": None})
    state: dict = {"stop_all": stop_all}
    try:
        for x in items:
            if stop_all.is_set():
                raise LaneStop("another lane stopped all lanes (MEMCHANGE); not started: "
                               f"{x['case'].id}/cell{x['cell']}/run{x['run']}")
            cell = dataclasses.replace(cfg.cells[x["cell"]], room=room)
            outcome = Run(cfg, env, out, x["case"], cell, x["run"], collect, state).execute(retry)
            res["runs"].append((x["case"].id, x["cell"], x["run"], outcome))
    except LaneStop as e:
        res["stopped"] = str(e)
        out(f"[room{room}] lane stopped: {e}", "error")
    except Exception as e:  # unexpected: stop this lane only, keep the others going
        res["stopped"] = f"{type(e).__name__}: {e}"
        out(f"[room{room}] lane crashed: {type(e).__name__}: {e}", "error")


def cmd_run(cfg, env, out, cases, cells, runs, retry, collect, as_json) -> int:
    problems = preflight(cfg, env, out, cells)
    if problems:
        for p in problems:
            out(f"preflight: {p}", "error")
        out("Nothing was sent. Fix the items above, then run `preflight` again.", "error")
        return EXIT_MISMATCH if any(p.startswith("P1 cell") for p in problems) else EXIT_USAGE
    plan = build_plan(cfg, cells, cases, runs)
    lanes: dict[int, list[dict]] = {}
    for x in plan:
        lanes.setdefault(x["room"], []).append(x)
    out(f"{'DRY-RUN: ' if env.dry else ''}{len(plan)} run(s) in {len(lanes)} room lane(s); "
        f"order={cfg.order} seed={cfg.seed} rotate_rooms={cfg.rotate_rooms}; "
        f"cases {cfg.cases_file} sha256 {cfg.cases_sha256}; "
        f"evidence: {cfg.evidence_root}")
    env.mkdir(cfg.evidence_root)
    plan_path = cfg.evidence_root / f"plan-{utc_now().strftime('%Y%m%dT%H%M%SZ')}.tsv"
    env.write(plan_path, plan_text(plan, cfg))
    out(("plan (would be written to " if env.dry else "plan written to ") + f"{plan_path}" +
         (")\n" + plan_text(plan, cfg) if env.dry else ""))
    results: dict = {}
    stop_all = threading.Event()
    threads = [threading.Thread(target=lane, name=f"room{room}", args=(
        cfg, env, out, room, items, retry, collect, results, stop_all))
        for room, items in lanes.items()]
    for t in threads:  # dry-run: one lane after the other, so the plan reads top to bottom
        t.start()
        if env.dry:
            t.join()
    for t in threads:
        t.join()
    summary = {f"room{room}": {"runs": [{"case": k, "cell": c, "run": r, "outcome": o}
                                        for k, c, r, o in v["runs"]], "stopped": v["stopped"]}
               for room, v in sorted(results.items())}
    if as_json:
        print(json.dumps(summary, indent=1))
    else:
        for c, v in summary.items():
            counts: dict[str, int] = {}
            for x in v["runs"]:
                counts[x["outcome"]] = counts.get(x["outcome"], 0) + 1
            out(f"{c}: {counts or 'no runs'}"
                + (f"  STOPPED: {v['stopped']}" if v["stopped"] else ""))
    if any(v["stopped"] and "MODELMISMATCH" in v["stopped"] for v in summary.values()):
        return EXIT_MISMATCH
    bad = {"ABORTED", "TIMEOUT", "EXITED", "MODELMISMATCH"}
    if any(v["stopped"] or any(x["outcome"] in bad for x in v["runs"])
           for v in summary.values()):
        return EXIT_RUNFAIL
    return EXIT_OK


def cmd_status(cfg, cases, cells, runs, as_json) -> int:
    rows = []
    for case in cases:
        for c in cells:
            for r in runs:
                ev = cfg.evidence_root / case.id / f"cell{c}" / f"run{r}"
                res = ev / "result.txt"
                if res.is_file():
                    state = (res.read_text().split() or ["?"])[0]
                else:
                    state = "PARTIAL" if ev.is_dir() and any(ev.iterdir()) else "MISSING"
                rows.append({"case": case.id, "cell": c, "run": r, "state": state,
                             "transcripts": (ev / "transcripts.json").is_file()})
    if as_json:
        print(json.dumps(rows, indent=1))
        return EXIT_OK
    print(f"{'case':<6}{'cell':<6}{'run':<5}{'state':<15}transcripts")
    for x in rows:
        print(f"{x['case']:<6}{x['cell']:<6}{x['run']:<5}{x['state']:<15}"
              f"{'yes' if x['transcripts'] else 'no'}")
    print(f"{sum(x['state'] not in ('MISSING', 'PARTIAL') for x in rows)}/{len(rows)} finished")
    return EXIT_OK


EPILOG = """examples:
  evals_runner.py --config cells.toml preflight
  evals_runner.py --config cells.toml --dry-run run-one --case K1 --cell 2 --run 1
  evals_runner.py --config cells.toml run-one --case K1 --cell 2 --run 1
  evals_runner.py --config cells.toml run --cells 2,3 --runs 1-2     # lanes in parallel
  evals_runner.py --config cells.toml status
  evals_runner.py --config cells.toml collect-transcripts   # whoever may read ~/.claude/projects

exit codes: 0 ok; 1 config/usage error (nothing sent); 2 a run ABORTED/TIMEOUT/EXITED;
            3 MODELMISMATCH (lane stopped, or found by collect-transcripts)
run/run-one need AGENTSCOMMANDER_BINARY_PATH, AGENTSCOMMANDER_TOKEN and AGENTSCOMMANDER_ROOT
of the Root Agent session. --config may also come from EVALS_RUNNER_CONFIG."""


def build_parser() -> argparse.ArgumentParser:
    p = argparse.ArgumentParser(
        prog="evals_runner.py", epilog=EPILOG,
        formatter_class=argparse.RawDescriptionHelpFormatter,
        description="Run AgentsCommander context evals: send a case prompt to an eval room "
                    "coordinator with a given profile, wait, capture evidence, close.")
    p.add_argument("--version", action="version", version=VERSION)
    g = p.add_argument_group("global options (put them before the command)")
    g.add_argument("--config", type=Path, help=f"cells config TOML (or ${CONFIG_ENV})")
    g.add_argument("--cases-file", type=Path, help="override cases_file from the config")
    g.add_argument("--evidence-root", type=Path, help="override evidence_root from the config")
    g.add_argument("--dry-run", action="store_true",
                   help="print every step; send, close and write nothing")
    g.add_argument("--offline", action="store_true",
                   help="with --dry-run: also skip read-only CLI calls and /proc")
    g.add_argument("--no-proc", action="store_true",
                   help="skip the /proc launch proof (M2) even if the config enables it")
    g.add_argument("--pilot", action="store_true",
                   help="use the pilot evidence root (for status / collect-transcripts)")
    g.add_argument("--json", action="store_true", help="machine-readable summary on stdout")
    g.add_argument("-q", "--quiet", action="store_true", help="errors and summary only")
    g.add_argument("-v", "--verbose", action="store_true", help="also show each file write")
    sub = p.add_subparsers(dest="cmd", metavar="command")
    sub.add_parser("preflight", help="check env, config, cases, profiles, paths; changes nothing")
    one = sub.add_parser("run-one", help="run one (case, cell, run)")
    one.add_argument("--case", required=True)
    one.add_argument("--cell", required=True, type=int)
    one.add_argument("--run", required=True, type=int)
    many = sub.add_parser("run", help="run lanes (cells) in parallel, one run at a time each")
    for sp in (one, many):
        sp.add_argument("--retry", action="store_true",
                        help="move a partial, ABORTED or MODELMISMATCH run folder aside and "
                        "redo it")
        sp.add_argument("--collect-transcripts", action="store_true",
                        help="copy transcripts at S4 (only if you may read ~/.claude/projects)")
    many.add_argument("--cells", help="e.g. 2,3 (default: all cells in the config)")
    many.add_argument("--cases", help="e.g. K1,K2 (default: all, in file order)")
    many.add_argument("--runs", help="e.g. 1-3 or 2 (default 1-3)")
    st = sub.add_parser("status", help="finished / partial / missing per run")
    for a in ("--cells", "--cases", "--runs"):
        st.add_argument(a)
    pi = sub.add_parser("pilot", help="like `run`, but always into the pilot evidence root "
                        "(pilot_evidence_root, default <evidence_root>-pilot)")
    pi.add_argument("--retry", action="store_true",
                    help="move a partial, ABORTED or MODELMISMATCH run folder aside and "
                    "redo it")
    pi.add_argument("--collect-transcripts", action="store_true",
                    help="copy transcripts at S4 (only if you may read ~/.claude/projects)")
    pi.add_argument("--cells", help="default: pilot_cells from the config")
    pi.add_argument("--cases", help="default: all, in file order")
    pi.add_argument("--runs", help="default: pilot_runs from the config")
    sub.add_parser("pilot-check", help="report the pilot checks (birth time, raise-hand "
                   "receipt/response fields, K3 archive copies, CLAUDE.md content)")
    co = sub.add_parser("collect-transcripts",
                        help="copy coordinator/member transcripts into the evidence folders")
    co.add_argument("--cells")
    return p


def main(argv: list[str] | None = None) -> int:
    parser = build_parser()
    args = parser.parse_args(argv)
    if not args.cmd:
        parser.print_help()
        return EXIT_USAGE
    if args.offline and not args.dry_run:
        print("error: --offline only works with --dry-run", file=sys.stderr)
        return EXIT_USAGE
    try:
        cfg = load_config(args.config, {
            "evidence_root": str(args.evidence_root) if args.evidence_root else None,
            "cases_file": str(args.cases_file) if args.cases_file else None})
        if args.no_proc:
            cfg.use_proc = False
        pilot_root = Path(norm(cfg.pilot_evidence_root or f"{cfg.evidence_root}-pilot"))
        if pilot_root == cfg.evidence_root:
            raise UsageError("pilot_evidence_root must differ from evidence_root, so pilot runs "
                             "never mix with results")
        if args.pilot or args.cmd == "pilot":
            cfg.evidence_root = pilot_root
            if args.cmd in ("pilot", "status"):  # pilot defaults for cells and runs
                args.cells = args.cells or ",".join(map(str, cfg.pilot_cells)) or None
                args.runs = args.runs or ",".join(map(str, cfg.pilot_runs)) or None
        writes_log = not args.dry_run and args.cmd in ("run", "run-one", "pilot",
                                                       "collect-transcripts")
        log = cfg.evidence_root / "runner.log" if writes_log else None
        if log:
            log.parent.mkdir(parents=True, exist_ok=True)
        out = Out(args.quiet, args.verbose, log)
        env = Env(args.dry_run, args.offline, out)
        if args.cmd == "pilot-check":
            if not (args.pilot or args.evidence_root):
                cfg.evidence_root = pilot_root
            return cmd_pilot_check(cfg, out)
        if args.cmd == "collect-transcripts":
            return cmd_collect(cfg, env, out, parse_list(args.cells, int))
        cases = load_cases(cfg.cases_file, cfg)
        if args.cmd == "preflight":
            problems = preflight(cfg, env, out, sorted(cfg.cells))
            for p in problems:
                out(f"preflight: {p}", "error")
            out(f"cases file {cfg.cases_file} sha256 {cfg.cases_sha256}")
            out(f"cases: {', '.join(c.id for c in cases)}; cells: {sorted(cfg.cells)}; "
                f"{'FAIL' if problems else 'OK'}")
            return EXIT_USAGE if problems else EXIT_OK
        if args.cmd == "status":
            cells, sel, runs = select(cfg, cases, args)
            return cmd_status(cfg, sel, cells, runs, args.json)
        if args.cmd == "run-one":
            args.cells, args.cases, args.runs = str(args.cell), args.case, str(args.run)
        cells, sel, runs = select(cfg, cases, args)
        return cmd_run(cfg, env, out, sel, cells, runs, args.retry, args.collect_transcripts,
                       args.json)
    except UsageError as e:
        print(f"error: {e}", file=sys.stderr)
        return EXIT_USAGE
    except KeyboardInterrupt:
        print("interrupted: the current run may be partial; `status` shows it; rerun with "
              "--retry", file=sys.stderr)
        return 130


if __name__ == "__main__":
    sys.exit(main())
