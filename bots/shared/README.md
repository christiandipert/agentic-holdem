# Shared data

Files here are **generated**, committed, and read by bots at `entry`.

## `preflop_equity.csv`

Every one of the 169 starting-hand classes with its measured heads-up equity
against one random hand, strongest first:

```
rank,hand,equity
1,AA,0.8518
2,KK,0.8231
...
169,32o,0.3242
```

Regenerate it with:

```sh
make preflop-table
```

which is `holdem preflop-table --csv --samples 200000 --seed 20261103`. The
seed is pinned so that regenerating produces the same file and a diff shows a
real change rather than sampling noise.

### Why a file instead of a table in each bot

`py_tight` and `js_lag` both want a preflop hand ranking. Pasting the numbers
into each of them means two copies to keep in step, and a bot carrying a
hard-coded chart cannot tell you where the chart came from.

Reading it at `entry` is allowed and cheap: `AGENT_SPEC.md` §2 gives every bot
a 10-second startup budget and read-only disk access *at entry time*, which is
exactly what precomputed tables are for. Do not read files mid-hand — the host
has a network-mounted home directory and the latency is real.

`py_tight` loads this file at `entry` and falls back to the Chen formula if it
is missing, so the bot still runs in a tree where the file was never generated.
That fallback is worth reading: the Chen formula is off by about 7 points of
equity on average and **undervalues every pocket pair by roughly 15**, which is
the difference between raising with tens and folding them. A cheap heuristic is
a reasonable thing to ship; knowing how wrong it is, is better.
