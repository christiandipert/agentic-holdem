#!/usr/bin/env python3
"""Handshakes, then never answers a decision.

It also ignores `shutdown` and its stdin closing, so nothing short of a kill
stops it. It prints its pid to stderr first, so a test can check it is gone.
"""
import json, os, sys, time

print(os.getpid(), file=sys.stderr, flush=True)
for line in sys.stdin:
    try:
        m = json.loads(line)
    except json.JSONDecodeError:
        continue
    t = m.get("type")
    if t == "entry":
        print(json.dumps({"v": 1, "type": "ready", "id": m["id"], "name": "hang"}), flush=True)
    elif t == "action_request":
        while True:
            time.sleep(3600)
