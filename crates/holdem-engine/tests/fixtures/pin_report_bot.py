#!/usr/bin/env python3
"""Plays check-or-call, and first reports which CPUs it may run on.

Writes two lines to stderr: `self <cpus>` for itself, and `child <cpus>` for
a process it starts, so a test can check that the pin covers what a bot
spawns as well as the bot.
"""
import json, os, subprocess, sys

def cpus():
    return ",".join(str(c) for c in sorted(os.sched_getaffinity(0)))

print("self", cpus(), file=sys.stderr, flush=True)
child = subprocess.run(
    [sys.executable, "-c", "import os; print(','.join(str(c) for c in sorted(os.sched_getaffinity(0))))"],
    capture_output=True, text=True,
).stdout.strip()
print("child", child, file=sys.stderr, flush=True)

for line in sys.stdin:
    try:
        m = json.loads(line)
    except json.JSONDecodeError:
        continue
    t = m.get("type")
    if t == "entry":
        print(json.dumps({"v": 1, "type": "ready", "id": m["id"], "name": "pin_report"}), flush=True)
    elif t == "action_request":
        action = "check" if m["to_call"] == 0 else "call"
        print(json.dumps({"v": 1, "type": "action", "id": m["id"], "action": action}), flush=True)
    elif t == "shutdown":
        break
