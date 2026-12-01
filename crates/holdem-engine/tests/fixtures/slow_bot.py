#!/usr/bin/env python3
"""Plays legally, but sleeps before some of its decisions.

argv[1] is a comma-separated list of delays in milliseconds, one per decision
in order; decisions past the end of the list are answered at once. Every
answer carries the id of the request it answers, however late it is, which is
exactly what a slow but honest bot does.
"""
import json, sys, time

delays = [int(x) for x in sys.argv[1].split(",")] if len(sys.argv) > 1 else []
asked = 0
for line in sys.stdin:
    try:
        m = json.loads(line)
    except json.JSONDecodeError:
        continue
    t = m.get("type")
    if t == "entry":
        print(json.dumps({"v": 1, "type": "ready", "id": m["id"], "name": "slow"}), flush=True)
    elif t == "action_request":
        if asked < len(delays):
            time.sleep(delays[asked] / 1000)
        asked += 1
        action = "check" if m["to_call"] == 0 else "call"
        print(json.dumps({"v": 1, "type": "action", "id": m["id"], "action": action}), flush=True)
    elif t == "shutdown":
        break
