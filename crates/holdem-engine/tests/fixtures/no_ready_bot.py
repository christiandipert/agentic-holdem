#!/usr/bin/env python3
"""Reads `entry` and never answers it, but stays alive.

Unlike silent_bot.py, whose pipe closes at once, this one keeps the pipe open,
so only a deadline can tell it apart from a bot that is slow to start. It
prints its pid to stderr first, so a test can check it is gone.
"""
import os, sys, time

print(os.getpid(), file=sys.stderr, flush=True)
sys.stdin.readline()
while True:
    time.sleep(3600)
