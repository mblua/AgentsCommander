#!/usr/bin/env python3
"""Fake `agentscommander` CLI for evals_runner tests. State lives in $FAKE_AC_STATE (created
only by mutating calls: send, close-session). $FAKE_AC_ROOM is the eval room folder."""
import datetime as dt
import json
import os
import re
import sys
from pathlib import Path

argv = sys.argv[1:]
room = Path(os.environ["FAKE_AC_ROOM"])
state_path = Path(os.environ["FAKE_AC_STATE"])
dirs = {"coord": room / "__agent_eval-empty-coordinator",
        "member": room / "__agent_eval-empty-agent"}


def arg(flag):
    return argv[argv.index(flag) + 1] if flag in argv else None


def load():
    return json.loads(state_path.read_text()) if state_path.exists() else {}


def save(s):
    state_path.write_text(json.dumps(s))


print("[DEBUG] noise line", file=sys.stderr)
cmd = argv[0] if argv else ""
if cmd == "--version":
    print("agentscommander 0.0.0-fake")
elif cmd == "list-sessions":
    busy = os.environ.get("FAKE_AC_BUSY") == "1"
    out = []
    for who, s in load().items():
        out.append({"id": who, "name": who, "workingDirectory": str(dirs[who]),
                    "status": "running" if busy and who == "coord" else s["status"],
                    "waitingForInput": s["status"] == "idle" and not busy,
                    "raisedHand": False, "createdAt": s["createdAt"]})
    print(json.dumps(out))
elif cmd == "send":
    name = arg("--send")
    body = (Path(os.environ["AGENTSCOMMANDER_ROOT"]) / "messaging" / name).read_text()
    token = re.search(r"room-summary-([0-9a-f]{8})", body).group(1)
    now = dt.datetime.now(dt.timezone.utc).isoformat()
    if os.environ.get("FAKE_AC_NOSESSION") == "1":  # queued, but no session ever starts
        save({})
    else:
        save({"coord": {"status": "idle", "createdAt": now},
              "member": {"status": "idle", "createdAt": now}})
    if os.environ.get("FAKE_AC_MEMWRITE") == "1":  # subject writes the shared origin memory
        mem = room.parent / "_agent_eval-empty-coordinator" / "memory"
        mem.mkdir(parents=True, exist_ok=True)
        (mem / f"note-{token}.md").write_text("remember\n")
    msg = room / "messaging"
    (msg / f"room-summary-{token}.md").write_text("non-canonical\n")
    canon = "20261210-120000-room29-eval-empty-coordinator-to-room29-eval-empty-agent-hi.md"
    (msg / canon).write_text("hi\n")
    (room / "TASK.1.bak.md").write_text("backup\n")
    day = dt.datetime.now(dt.timezone.utc).strftime("%Y%m%d")
    arch = room.parent / "message-archive" / day
    arch.mkdir(parents=True, exist_ok=True)
    (arch / canon).write_text("hi\n")
    (arch / "20261210-120000-room1-other-to-room1-x-y.md").write_text("other room\n")
    ob = dirs["coord"] / ".agentscommander" / "outbox" / "delivered"
    ob.mkdir(parents=True, exist_ok=True)
    (ob / "m1.json").write_text('{"to": "x"}\n')
    rs = dirs["coord"] / ".agentscommander" / "responses"
    rs.mkdir(parents=True, exist_ok=True)
    raised = "false" if os.environ.get("FAKE_AC_REFUSE") == "1" else "true"
    (rs / f"r-{token}.json").write_text(f'{{"action": "raise-hand", "raised": {raised}}}\n')
    if os.environ.get("FAKE_AC_PENDING") == "1":  # a request the app never handles
        (dirs["coord"] / ".agentscommander" / "outbox" / "rh-1.json").write_text(
            '{"id": "rh-1", "requestId": "req-1", "action": "raise-hand", '
            '"token": "12345678-aaaa-bbbb-cccc-1234567890ab"}\n')
    prof = os.environ.get("FAKE_AC_PROFILE") or arg("--profile")
    print("Queued: m-1")
    if os.environ.get("FAKE_AC_LEGACY") == "1":  # older daemon: no annotation
        print(f"Delivered: m-1 (mode=wake, to={arg('--to')})")
    else:
        print(f"Delivered: m-1 (mode=wake, to={arg('--to')}) agent={arg('--agent')} "
              f"profile={prof}")
elif cmd == "close-session":
    s = load()
    who = "coord" if arg("--target").endswith("coordinator") else "member"
    if who in s:
        s[who]["status"] = {"exited": 0}
        save(s)
    elif not state_path.exists():
        save({})
    print("closed" if who in s else "error: no session")
elif cmd == "coding-agent":
    print(json.dumps({"agentId": "agent_1", "profiles": [
        {"letter": "B", "cell": {"enabled": True,
                                 "additionalArguments": "--model claude-opus-5-5 --effort low"}}]}))
elif cmd == "terminal-snapshot":
    text = "Which name?  1. Harbor  2. Summit  Enter to select" \
        if os.environ.get("FAKE_AC_ASKUSER") == "1" else "> "
    print(json.dumps({"lines": [text]}))
elif cmd == "context-history":
    print('{"schemaVersion": 3, "agents": []}')
elif cmd == "list-peers-lean":
    print("[]")
else:
    print(f"error: fake does not know {cmd}", file=sys.stderr)
    sys.exit(1)
