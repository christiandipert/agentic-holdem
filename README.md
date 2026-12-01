# agentic-holdem

A Rust platform where poker agents compete at No-Limit Texas Hold'em. Bots may be written in any language:
they speak line-oriented JSON over stdin/stdout, so the engine cannot tell a Rust bot from a Python one.

- **`AGENT_SPEC.md`** — **start here if you are writing a bot.** The normative, language-independent description of the interface and the game.
- **`bots/README.md`** — the bots that ship with it, and how to register your own.
- **`PLAN.md`** — the platform design and the reasoning behind it, including the language-agnostic contract (Addendum A) and CPU affinity (Addendum B). **`SPEC.md`** is the project brief.
- **[Project record](#project-record)** — for CS 378: starting point, what changed since the proposal, who built what, and how we used coding agents.

## Quick start

```sh
make        # build the engine and every compiled bot
make play   # play a match (prompts for the starting stack)
make help   # every other target
```

Run it from the repository root — bots are located relative to the working directory, and the engine says where
you are if you are elsewhere. Only Rust 1.75+ is required; a missing `g++`, `python3`, `javac`, `go`, `node` or
`ruby` costs you the bots in that language and nothing else.

## Demo

Eight steps, in order, from a fresh clone. Nothing needs credentials, paid services or private data; only the
first `make` needs the network, to fetch crates. Times are from a UT CS lab machine.

```sh
git clone git@github.com:christiandipert/agentic-holdem.git && cd agentic-holdem
```

**1. Build everything** — the engine, and every bot whose toolchain is present (~30 s).

```sh
make
```

**2. Run every test** (~10 s). 93 tests: the evaluator, pot and chip-conservation invariants, blind order,
determinism, the registry, misbehaving bots, the clock, known hands, and pinning.

```sh
make test
```

**3. Put all nine bots through the protocol checker** (~5 s). Every line must say `ok`.

```sh
make check-bots
```

**4. Play one match, with the cards fixed so it replays exactly.** Watch `viol`, `norm` and `tmo` stay `0`,
chip conservation say `OK`, and the last line name the core each bot ran on.

```sh
./target/release/holdem --chips 10000 --hands 50 --seed 42 --bot cpp_equity --bot java_nit
```

```
agent                chips       net    bb/100   hands actions    won  viol  norm   tmo  bank
cpp_equity           16838     +6838     136.8      50      65     41     0     0     0     -
java_nit              3162     -6838    -136.8      50      92      9     0     0     0     -

hands played: 50   chip conservation: 20000 == 20000  OK
cpu: pinned, one physical core per subprocess bot — cpp_equity cpu2, java_nit cpu4
```

**5. The clock, shortened to seconds.** The first bot takes 1.5 s on each of its first two decisions: the time
bank covers the first, the second is a timeout (`tmo 1`, `bank used`). The second bot never answers at all, and
is disqualified after two misses in a row — the match stops early.

```sh
./target/release/holdem --chips 10000 --hands 3 --seed 1 --timeout 1 --time-bank 2 --quiet \
    --bot "python3 crates/holdem-engine/tests/fixtures/slow_bot.py 1500,1500" --bot py_caller

./target/release/holdem --chips 10000 --hands 20 --seed 1 --timeout 1 --time-bank 2 --quiet \
    --bot "python3 crates/holdem-engine/tests/fixtures/hang_bot.py" --bot py_caller
```

**6. Hands whose winner is worked out by hand,** not by the engine — the expected result is in each test's
comment. Then plant the bug they originally caught: restore the pot code from before the fix and the odd-chip
hand fails, because the engine reports two pots where there is one.

```sh
cargo test --test known_hands

git restore --source=5885e49~1 -- crates/holdem-core/src/pot.rs
cargo test --test known_hands odd_chip     # fails: left 2, right 1
git restore --source=HEAD -- crates/holdem-core/src/pot.rs
cargo test --test known_hands odd_chip     # passes
```

**7. Check the pinning from the bots' own side** — each bot reads its affinity out of the kernel and reports it,
and the test compares that against the plan.

```sh
cargo test --test pinning
```

**8. The round robin: every pairing, both seats.** 72 matches in about 1m25s. `viol` and `norm` must be `0` for
every bot and chip conservation `OK` in every match.

```sh
make tournament
```

Optional, and the nicest thing to look at — the live viewer. `make gui` finds a new enough toolchain (it needs
Rust 1.89+); `make shot` renders a table to `table.png` if you have no display.

```sh
make watch
```

## Commands

`make` is a convenience: anything it can do, `./target/release/holdem` can do directly, and `--help` is the
authoritative list.

| | |
|---|---|
| `holdem` | one match: `--chips --sb --bb --hands --seed --quiet --fixed-stacks --timeout --time-bank` |
| `holdem tournament` | every pairing, both seats; adds `--rounds` |
| `holdem conformance --bot <b>` | check one bot against the protocol |
| `holdem preflop-table [--csv]` | measured equity of all 169 starting hands |
| `holdem --list-bots [--names]` | the registered bots |
| `--bot <name\|argv>` | a registered name, or a command line; repeatable |

The report gives each bot `chips`, `net`, `bb/100`, `hands`, `actions`, `won`, `viol`, `norm`, `tmo` and `bank`,
then re-counts every chip in play: **`viol` and `norm` must be 0** — illegal actions and near-misses corrected
for a bot — and the chip line must say `OK`. `tmo` counts missed deadlines and `bank` says whether the
one-per-match extension has opened. A match ends the moment one bot busts, so the starting stack matters more
than `--hands`, and it changes which strategy is correct; `--seed` replays a match exactly.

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

## If something goes wrong

| Symptom | Cause and fix |
|---|---|
| `unknown bot "..."` | the name is not registered; the list it prints is what is available |
| `bot ... has not been built yet` | run the `make` line it names, or just `make` |
| `bot executable not found`, *current directory* hint | you are not in the repository root; `cd` there |
| `warning: skipping <bot> (not built)` | that bot's runtime is missing; the rest still play |
| a match pauses for 20 s | a bot is slow or stuck. Two misses in a row disqualify it; shorten the wait with `--timeout`/`--time-bank` |
| the GUI build wants a newer `cargo` | use `make gui`, which finds one that is new enough |
| a bot has a high `viol` count | run `holdem conformance --bot <it>`, which names the rule it is breaking |

## Layout

`holdem-agent` is the public agent contract and the only crate a bot needs; `holdem-core` is cards, decks, the hand
evaluator and pot math; `holdem-engine` is the hand loop, betting rules, bindings, wire protocol, clock and core
allocation; `holdem-registry` reads `bots/*/bot.json`; `holdem-bots` seats in-process Rust bots; `holdem-cli` is
the binary; `holdem-gui` is the viewer, in its own workspace.

## Tests and status

`make test` covers hand-evaluator correctness, side-pot and chip-conservation invariants, heads-up blind order,
determinism from a seed, registry resolution, and a suite of deliberately misbehaving bots — malformed replies,
mismatched ids, a bot that exits mid-match — proving bad behaviour is penalised rather than fatal. Three suites
cover the work added later: `tests/clock.rs` (a bot saved by its bank, a late reply discarded, a bot that hangs,
one that never starts up), `tests/known_hands.rs` (ten scripted hands whose winner is worked out by hand), and
`tests/pinning.rs` (each bot's affinity read back from the kernel).

Implemented: the game loop and the JSON protocol, with the two-tier invalid-action policy. The clock is
enforced for subprocess bots — a 10 s startup limit, the 20 s deadline, and a one-per-match 60 s time bank
(`AGENT_SPEC.md` §3); two missed decisions in a row disqualify and kill the bot. CPU pinning is wired up: each
subprocess bot gets its own physical core, planned from the machine's layout at the start of every match, and
the report says where each bot ran.

Not implemented, by design (see `PLAN.md` Addendum B): the warmup pass before hand 1, logging CPU time beside
wall time, and a per-match host record. In-process Rust bots are not clocked, because a call on the engine's
own thread cannot be interrupted, so an in-process bot that loops forever still wedges a match; `rs_minimal` is
the only one. Pinning is not exclusive — the lab machines are shared, and a bot can widen its own affinity;
a match with more bots than fast cores runs unpinned and says so.

## Project record

CS 378 Agentic AI final project, by Thomas Pham and Chris Dipert. The proposal is in `SPEC.md`; `PLAN.md` is the
design worked out from it before any code.

### Starting point

The repository began empty. Its first commit, `9dd689d` (tagged `start`), is a two-line README; everything else
was written for this project, and nothing comes from course homework. To see all of it:

```sh
git diff --stat start..main
```

### Reused libraries

None of them knows anything about poker. The hand evaluator, pot and side-pot math, betting rules, wire
protocol, clock and core allocation are all in this repository.

| Library | Used for |
|---|---|
| [`serde_json`](https://crates.io/crates/serde_json) | reading and writing the JSON-lines protocol |
| [`rand`](https://crates.io/crates/rand), [`rand_chacha`](https://crates.io/crates/rand_chacha) | the seeded, reproducible shuffle |
| [`libc`](https://crates.io/crates/libc) | `sched_setaffinity` / `sched_getaffinity` for CPU pinning |
| [`eframe`](https://crates.io/crates/eframe) (egui) | the GUI viewer only |

The bots use nothing beyond their own language's standard library.

### What changed since the proposal

| The proposal said | What was built | Why |
|---|---|---|
| heads-up Texas Hold'em | 2 to 6 seats, heads-up by default | the betting rules are written for any number of seats at no extra cost; six is the number of fast cores on the original reference host (`PLAN.md` §B.4) |
| an `entry()` / `on_action()` interface in Rust | that interface, **plus** a JSON-lines protocol any language can speak | so bots can be written in any language; the engine cannot tell the two apart (`PLAN.md` Addendum A) |
| about six example agents | nine: three minimal examples and six strategy bots in six languages | the examples are for copying, the six are for competing |
| an option to request extra time, up to a cap | a time bank that opens by itself on the first overrun, once per match; two missed deadlines in a row disqualify the bot | no new action to specify or abuse, and a bot that hangs is still stopped (`PLAN.md` §3.2, `AGENT_SPEC.md` §3) |
| errors default to folding | check if nothing is owed, otherwise fold; near-misses with one obvious meaning, such as an oversized raise, are corrected instead | folding when a check is free punishes a bot for nothing (`AGENT_SPEC.md` §5.2) |
| evaluate existing libraries for hand evaluation | our own evaluator, which scores all 21 five-card subsets of seven cards | `PLAN.md` §5.2 planned a benchmark against existing crates as well; it was not done |
| a command-line fallback instead of a web interface | the command line plus a native GUI viewer; no web interface | |
| — | added: round-robin tournaments, a fixed-stacks measurement mode, a protocol checker for bots, a measured preflop table, CPU pinning | one match is too noisy to rank bots, so tournaments and fixed stacks; broken bots are cheaper to catch before a match, so the checker; several bots rank starting hands, so the table; and no bot should get a faster core than its opponent, so pinning |

### Who built what

**Chris Dipert** — the platform and the bots. The design (`PLAN.md`, `AGENT_SPEC.md`), the agent contract, cards,
deck, hand evaluator and pot math, the wire protocol, the hand loop and betting rules, the subprocess and
in-process bindings, the command line, the bot registry, fixed stacks, tournaments, the conformance checker, the
preflop table, the GUI viewer, and all nine bots. Commits `3179f4e` to `cc8be05`.

**Thomas Pham** — three things the proposal promised that the platform did not yet do, and the tests behind them.
Commits `dbccc94` to `d3bd2e7`.
- **The clock.** The 20 s deadline and time bank were sent to bots but never enforced, so a bot that stopped
  answering froze the match. Now every wait is bounded, late replies are discarded, and two misses in a row
  disqualify and kill the bot. Tests: `crates/holdem-engine/tests/clock.rs`.
- **Hands with known winners.** Scripted decks, and ten hands whose result is worked out by hand. They found a
  real bug in the pot code, now fixed (`5885e49`). Tests: `crates/holdem-engine/tests/known_hands.rs`.
- **CPU pinning.** One physical core per bot, planned from each machine's own CPU layout. Code:
  `crates/holdem-engine/src/affinity.rs`; tests: `crates/holdem-engine/tests/pinning.rs`.

### How we used coding agents

We both used Claude Code with Claude Opus; every commit after the first carries its `Co-Authored-By` line.

**Thomas.** Claude read the repository and the proposal, found the gaps between what was promised and what was
built, and proposed a plan for each step. Thomas chose what to build and settled the open decisions: disqualify a
bot after two missed deadlines in a row, rather than never or after the first; build CPU pinning rather than only
soften the documentation; plan cores from each machine's layout rather than from `PLAN.md`'s fixed table. Claude
wrote the code and tests, and Thomas reviewed each step's diff before it went into the pull request.

Agent output was checked against things outside the code: expected results worked out by hand from the rules of
poker, bugs planted on purpose to confirm a test fails, and the kernel's own view of each bot's CPUs in
`/proc/<pid>/status`. That checking caught the agent's own mistakes as well as the engine's: a test that expected
"two pair" for K K A 9 7, which is one pair; a test that checked a disqualified bot was dead only after the
match, when the point is that it dies at once; and a test gap where the command line could drop the CPU plan
while the report still claimed it.

**Chris.** *TODO(Chris): how you directed the agent, a decision that was yours rather than its, and something it
got wrong that you caught.*

### Known limitations

- **An in-process Rust bot that loops forever hangs the match.** It runs on the engine's own thread, which cannot
  be interrupted; only subprocess bots are clocked. `rs_minimal` is the only in-process bot.
- **Writes to a bot are not time-limited.** A bot that stays alive but stops reading its input would block the
  engine once about 64 KB of messages queue up. The two-miss rule removes a bot that stops answering long before that.
- **Pinning is not exclusive, and not a wall.** Other users' processes can run on a bot's core, and a bot can
  widen its own affinity. Making either impossible needs root.
- **Not built from `PLAN.md`:** the evaluator benchmark (§5.2), the warmup pass and CPU-time logging (Addendum B),
  and match logs with replay (§6). `PLAN.md` is the design as first worked out, not a description of what exists.
