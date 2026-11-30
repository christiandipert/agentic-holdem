# agentic-holdem

A Rust platform where poker agents compete at No-Limit Texas Hold'em. Bots may be written in any language:
they speak line-oriented JSON over stdin/stdout, so the engine cannot tell a Rust bot from a Python one.

- **`AGENT_SPEC.md`** — **start here if you are writing a bot.** The normative, language-independent description of the interface and the game.
- **`bots/README.md`** — the bots that ship with it, and how to register your own.
- **`PLAN.md`** — the platform design and the reasoning behind it, including the language-agnostic contract (Addendum A) and CPU affinity (Addendum B). **`SPEC.md`** is the project brief.

## Quick start

```sh
make        # build the engine and every compiled bot
make play   # play a match (prompts for the starting stack)
make help   # every other target
```

Run it from the repository root — bots are located relative to the working directory, and the engine says where
you are if you are elsewhere. Only Rust 1.75+ is required; a missing `g++`, `python3`, `javac`, `go`, `node` or
`ruby` costs you the bots in that language and nothing else.

## Commands

`make` is a convenience: anything it can do, `./target/release/holdem` can do directly, and `--help` is the
authoritative list.

| | |
|---|---|
| `holdem` | one match: `--chips --sb --bb --hands --seed --quiet --fixed-stacks` |
| `holdem tournament` | every pairing, both seats; adds `--rounds` |
| `holdem conformance --bot <b>` | check one bot against the protocol |
| `holdem preflop-table [--csv]` | measured equity of all 169 starting hands |
| `holdem --list-bots [--names]` | the registered bots |
| `--bot <name\|argv>` | a registered name, or a command line; repeatable |

The report gives each bot `chips`, `net`, `bb/100`, `hands`, `actions`, `won`, `viol` and `norm`, then
re-counts every chip in play: **`viol` and `norm` must be 0** — illegal actions and near-misses corrected
for a bot — and the chip line must say `OK`. A match ends the moment one bot busts, so the starting stack
matters more than `--hands`, and it changes which strategy is correct; `--seed` replays a match exactly.

## The bots

Nine ship with the arena: three minimal examples to copy — `py_caller`, `cpp_halfpot`, and `rs_minimal` for the
in-process Rust binding — and six house bots in six languages, each built around a different idea of what a poker
decision is. **[`bots/README.md`](bots/README.md)** introduces them, and documents how to register your own.

## Tournaments

One match is a noisy measurement — a couple of hundred hands are decided by a handful of big pots.
`make tournament` plays every pairing from both seats, so positional luck cancels, and prints a leaderboard and
a head-to-head grid, ranked on net chips rather than bb/100 — busting an opponent on hand 1 is a whole stack
won over one hand. Matches run one at a time deliberately: `AGENT_SPEC.md` §2.1 promises each bot a core to
itself, and sharing the machine would invalidate every search bot's budget.

`--fixed-stacks` restores every stack before each hand, so nobody busts and every match plays its full
`--hands`. That makes the result a win *rate* rather than a ±one-stack coin flip, and is the mode to measure
in when the difference you are hunting is small. Bots are told about it (`AGENT_SPEC.md` §7.5), and it is slower.

## Writing a bot

Read **`AGENT_SPEC.md`**. The short version: read one JSON object per line on stdin and write one per line on
stdout, answering `entry` with `ready` and each `action_request` with an `action`. **Flush after every reply**
— a buffered line is indistinguishable from a bot that never answered. `bots/py_caller/bot.py` is a complete
bot in about 40 lines of Python; copy it and change `decide()`. In Rust you may instead implement
`holdem_agent::Agent` and run in-process, with no pipe and no JSON, which
[`bots/rs_minimal/README.md`](bots/rs_minimal/README.md) weighs up. Bot stderr is captured under `runs/`.

Check it before dealing it a hand: `holdem conformance --bot "python3 my_bot.py"`, or `make check-bots` for
all of them. It walks a bot through the handshake, a message that must not be answered, an unknown type, five
decisions covering every branch of the action rules, a stale `id`, and a shutdown — built with the engine's
own message builders. It judges protocol and never strategy, names the rule behind each failure, and exits
non-zero if any check fails.

## The live GUI viewer

```sh
make gui      # build it; finds a toolchain new enough (it needs Rust 1.89+)
make watch    # build it and watch the six house bots play
make shot     # no display? render a six-bot table to table.png
```

`crates/holdem-gui` draws a real match rather than a recording: the engine runs on a worker thread and the channel
between them holds one event, so pausing backpressures it instead of dropping anything. It takes the same `--bot`
names as the CLI, and is not a workspace member: its dependency tree needs a far newer compiler than Rust 1.75.

## Layout

`holdem-agent` is the public agent contract and the only crate a bot needs; `holdem-core` is cards, decks, the hand
evaluator and pot math; `holdem-engine` is the hand loop, betting rules, bindings and wire protocol;
`holdem-registry` reads `bots/*/bot.json`; `holdem-bots` seats in-process Rust bots; `holdem-cli` is the binary.

## Tests and status

`make test` covers hand-evaluator correctness, side-pot and chip-conservation invariants, heads-up blind order,
determinism from a seed, registry resolution, and a suite of deliberately misbehaving bots — malformed replies,
mismatched ids, a bot that exits mid-match — proving bad behaviour is penalised rather than fatal.

Implemented: the game loop and the JSON protocol, with the two-tier invalid-action policy. Not yet, by design
(see `PLAN.md`): the 20-second deadline and the per-run time bank are **advisory**, sent to bots but not
enforced, and CPU pinning is not wired up. A bot that hangs will wedge a match; one that exits is handled cleanly.
