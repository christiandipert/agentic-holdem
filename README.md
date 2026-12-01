# agentic-holdem

A Rust platform where poker agents compete at No-Limit Texas Hold'em. Agents may
be written in any language: they speak a line-oriented JSON protocol over
stdin/stdout, so the engine cannot tell a Rust bot from a Python one.

- **`SPEC.md`** — the project spec.
- **`bots/README.md`** — the bots that ship with it, and how to register your own.
- **`PLAN.md`** — platform design and the reasoning behind it, including the
  language-agnostic contract (Addendum A) and CPU affinity (Addendum B).
- **`AGENT_SPEC.md`** — **start here if you are writing a bot.** The normative,
  language-independent description of the interface and the game.
- **[Project record](#project-record)** — for the CS 378 final project: the
  starting point, what changed since the proposal, reused libraries, who built
  what, how we used coding agents, the demo commands, and known limitations.

## Running it yourself

### Prerequisites

Everything needed is already standard on a Linux box:

| | Needed for | Check |
|---|---|---|
| Rust 1.75+ (`cargo`) | the engine | `cargo --version` |
| Rust 1.89+ | the optional GUI viewer — `make gui` finds it | see [the live GUI viewer](#the-live-gui-viewer) |
| `g++` with C++17 | the C++ bots | `g++ --version` |
| Python 3 | the Python bots | `python3 --version` |
| `javac` + `java` | `java_nit` | `javac --version` |
| `go` | `go_pushfold` | `go version` |
| `node` | `js_lag` | `node --version` |
| `ruby` | `rb_maniac` | `ruby --version` |
| *(nothing)* | `rs_minimal` — it is compiled into the arena | |

Only the first row is required. A missing runtime costs you the bots written in
that language and nothing else: `make bots` skips what it cannot build, and a
tournament skips what it cannot run.

### First run

```sh
git clone git@github.com:christiandipert/agentic-holdem.git
cd agentic-holdem

make        # build the engine and every bot
make play   # play a match
```

`make` with no target builds everything; `make help` lists the rest. Anything
`make` can do, the binary can do directly — `./target/release/holdem --help` —
and the Makefile exists only so that the first command you type is one word.

`make play` asks how many chips each bot starts with, then plays. Press Enter
to accept the default of 10,000:

```
Starting chips per bot [10000]:
=== agentic-holdem ===
seats 2   chips 10000   blinds 50/100   hands 200   seed 99
(replay this match exactly with --seed 99)

--- hand 1  button=cpp_halfpot  cpp_halfpot=10000  py_caller=10000
    cpp_halfpot posts SB 50   py_caller posts BB 100
      cpp_halfpot raise to 200
      py_caller call 100
    [flop] Th 4h 2d
      py_caller check
      cpp_halfpot bet to 200
      py_caller call 200
    [turn] Th 4h 2d 5d
      py_caller check
      cpp_halfpot bet to 400
      py_caller call 400
    [river] Th 4h 2d 5d 8h
      py_caller check
      cpp_halfpot bet to 800
      py_caller call 800
    pot 3200 -> cpp_halfpot with pair
    showdown  cpp_halfpot: Tc Ac   |   py_caller: 9c 3s

--- hand 2  button=py_caller  cpp_halfpot=11600  py_caller=8400
      ...

=== match report ===========================================
agent                chips       net    bb/100   hands actions    won  viol  norm   tmo  bank
py_caller            20000    +10000     322.6      31     185     19     0     0     0     -
cpp_halfpot              0    -10000    -322.6      31     122     12     0     0     0     -

hands played: 31   chip conservation: 20000 == 20000  OK
cpu: pinned, one physical core per subprocess bot — py_caller cpu2, cpp_halfpot cpu1
```

Two things to notice. The match ended after 31 hands rather than the 200
allowed, because `cpp_halfpot` ran out of chips — a match ends as soon as one
bot busts. And the seed above is only an example: without `--seed` the engine
picks one at random and prints it, so your cards will differ. Pass that seed
back to replay the identical match.


> **Run it from the repository root.** Bots are located relative to the current
> directory, so `cd agentic-holdem` first. If you don't, the engine says so and
> tells you where you are.

### Reading the output

| Column | Meaning |
|---|---|
| `chips` | final stack |
| `net` | chips won or lost over the match |
| `bb/100` | big blinds won per 100 hands — the standard poker win-rate unit |
| `hands` | hands this bot was dealt into |
| `actions` | decisions it was asked to make |
| `won` | hands it finished with more chips than it started |
| `viol` | illegal actions, each replaced by check-or-fold |
| `norm` | near-misses corrected for it, e.g. an oversized raise clamped to all-in |
| `tmo` | decisions it failed to answer in time, bank included; each is also a `viol` |
| `bank` | `used` once its one-per-match time bank has opened |

`viol` and `norm` are the ones to watch when writing a bot: **a well-behaved
bot scores 0 in both.** The line after the table re-counts every chip in play
and must always say `OK`. The last line says which CPU each bot was pinned to,
or `UNPINNED` and why.

Under [`--fixed-stacks`](#measuring-properly---fixed-stacks) the stacks are
restored before every hand, so `chips` is just the last hand's outcome and
`net` is the result. The report says so when that mode is on.

### Options

```sh
./target/release/holdem [OPTIONS]
```

| Option | Default | |
|---|---|---|
| `--bot <name\|argv>` | the two examples | a registered bot by name, or a command line; repeatable |
| `--chips <N>` | *prompts* | starting chips per bot |
| `--sb <N>` | 50 | small blind |
| `--bb <N>` | 100 | big blind |
| `--hands <N>` | 200 | hand limit; a match also ends when someone busts |
| `--seed <N>` | random | fixes the cards — same seed, same match |
| `--fixed-stacks` | off | reset every stack before each hand, so nobody busts |
| `--timeout <S>` | 20 | seconds per decision before the time bank opens; decimals allowed, 0 for no limit |
| `--time-bank <S>` | 60 | seconds of one-per-match extension; 0 for none |
| `--quiet` | off | print only the final report |
| `--list-bots` | | list the registered bots and exit |
| `--names` | | with `--list-bots`, print only names, one per line |
| `-h`, `--help` | | show this list |

`cargo run --release -p holdem-cli -- <options>` works too, if you would rather
not build first. Note the `--` separator there: it tells `cargo` that the flags
are for the program, not for cargo itself.

### The bots

Nine bots ship with the arena. Ask it which:

```sh
./target/release/holdem --list-bots            # the table below
./target/release/holdem --list-bots --names    # just the names, for a shell loop
```

```
bot          language     strategy
cpp_equity   C++17        Monte Carlo equity on every street, with no hand chart anywhere
cpp_halfpot  C++17        Wagers half the pot, every single time
go_pushfold  Go           Depth specialist: a push/fold chart when shallow, cheap prices when deep
java_nit     Java         Rock: a fixed premium range, value bets only, never bluffs
js_lag       Node.js      Loose-aggressive: preflop ranges, postflop heuristics, and bluffs on a seeded coin flip
py_caller    Python 3     Matches any bet; folds when it cannot cover it
py_tight     Python 3     Tight-aggressive: measured preflop equities, Monte Carlo rollouts after, opponent profiling
rb_maniac    Ruby         Maniac: raises almost always, folds almost never
rs_minimal   Rust         The in-process binding: checks when free, calls a cheap price, folds
```

Seat any of them by name — no paths, no interpreter, no remembering that the
Java bot needs a classpath:

```sh
./target/release/holdem --chips 10000 --bot cpp_equity --bot java_nit
```

`py_caller` and `cpp_halfpot` are the minimal examples to copy, and
`rs_minimal` is the same thing for the in-process Rust binding — it has no
process of its own and no JSON anywhere, which is the only way the arena ever
treats a bot differently. The other six are the house line-up, each built
around a different idea of what a poker decision is.
**[`bots/README.md`](bots/README.md)** introduces them, explains what a round
robin between them shows, and documents how to register a bot of your own so
that it too can be seated by name.

### Tournaments

One heads-up match is a noisy measurement — a couple of hundred hands are
decided by a handful of big pots. The round robin is the answer: every pairing,
played from both seats so positional luck cancels instead of accumulating.

```sh
make tournament                              # every registered bot
./target/release/holdem tournament --rounds 6 --bot py_tight --bot js_lag
```

| Option | Default | |
|---|---|---|
| `--rounds <N>` | 2 | matches per pairing; seats swap every other round |
| `--fixed-stacks` | off | no busting; every match plays its full `--hands` |
| `--bot <name\|argv>` | every registered bot | restrict the field; repeatable |
| `--seed <N>` | random | replays the entire tournament, match for match |
| `--quiet` | off | skip the per-match lines |

Plus `--chips`, `--sb`, `--bb` and `--hands`, which apply to every match. A
tournament never prompts for the stack; without `--chips` it uses 10,000.

The output is a leaderboard and a head-to-head grid:

```
[  1/72] cpp_equity    vs cpp_halfpot    cpp_equity    wins  +10000      21 hands   1m19s left
...

=== leaderboard =====================================================
bot                  net matches        won    bb/100   hands  viol  norm   tmo
py_tight          +86636      16   13 (81%)      61.3    1414     0     0     0
js_lag            +53266      16   11 (69%)      35.1    1518     0     0     0
cpp_equity        +37502      16   10 (62%)      33.9    1106     0     0     0
...

=== head to head, net big blinds =====================================
               cpp_equi cpp_half go_pushf java_nit   js_lag py_calle py_tight rb_mania rs_minim
cpp_equity            -     +200       +0      -48      +23     +200     -200       +0     +200
...

72 matches played in 1m21s   chip conservation: OK in every match
```

Three things about reading it:

- **It is ranked on `net`, not `bb/100`.** Most matches here end with somebody
  busted, so the hand count is itself part of the result — busting an opponent
  on hand 1 is a whole stack won over one hand, which makes for a bb/100 in the
  thousands and swamps the table. Net chips stay bounded by the stacks.
- **`viol` and `norm` must be zero for every bot.** Anything else is a protocol
  bug in that bot, not a strategy difference. The last line re-counts every
  chip of every match.
- **Every seed in the output is replayable on its own.** The whole tournament
  derives from the one printed seed, and each per-match line prints the seed
  that match used, so any single result can be reproduced — and narrated — with
  `--seed`.

Matches run one at a time, deliberately. Running them in parallel would be
faster and would also invalidate the result: `AGENT_SPEC.md` §2.1 promises each
bot a core to itself, and the moment two matches share the machine a search
bot's time budget starts depending on what else is running.

#### Measuring properly: `--fixed-stacks`

A normal match ends when somebody busts, which makes it a bad measuring
instrument: the result is always ±one stack, so two bots of genuinely different
quality can go 22–18 over forty matches and tell you nothing. Deeper stacks do
not help — these bots bust each other at a thousand big blinds just as
reliably.

`--fixed-stacks` resets every stack to the starting value before each hand.
Nobody can bust, every match plays its full `--hands` limit, and `net` becomes
a margin over a known number of hands instead of a coin flip:

```sh
./target/release/holdem tournament --fixed-stacks --rounds 20 --hands 400 \
    --bot py_tight --bot js_lag
```

Chips are still conserved hand by hand — the reset puts back exactly what the
table started with — and the report says plainly that the final stack is no
longer a result. This is the mode to use when comparing two versions of your
own bot, where the difference you are hunting is small.

**It is much slower,** and necessarily so: every match now plays its full
`--hands` instead of stopping at the first bust, which is the whole point. A
default `make tournament` finishes in about a minute and a half; the same field
with `--fixed-stacks --hands 300` takes most of an hour, because the Monte
Carlo bots think for milliseconds per decision and there are now hundreds of
thousands of decisions. The per-match line prints a running estimate of the
time left. Narrow the field with `--bot` when you only care about two of them.

Bots are told about it: `entry` carries `fixed_stacks`, because the stacks stop
being a history and anything inferred from them across hands becomes
meaningless. See `AGENT_SPEC.md` §7.5.

### Checking a bot

Before a bot plays a match, have the arena check that it speaks the protocol at
all:

```sh
./target/release/holdem conformance --bot my_bot
./target/release/holdem conformance --bot "python3 my_bot.py"
```

It walks the bot through a handshake, a message that must not be answered, a
type it cannot recognise, five scripted decisions, and a shutdown — and says
what went wrong in the terms the spec uses:

```
  [ok  ] entry -> ready                       calls itself "py_tight", 14ms
  [ok  ] hand_start -> silence                correctly sent no reply
  [ok  ] unknown type ignored                 correctly sent no reply
  [ok  ] action: preflop, nothing owed        bet in 167µs
  [ok  ] action: river, raising impossible    fold in 25ms
  [ok  ] id echoed                            answered id 7 with id 7
  [ok  ] decision time                        slowest decision 25ms
  [ok  ] shutdown -> exit                     exited promptly

PASS — py_tight conforms to protocol version 1.
```

The five decisions are chosen to cover every branch of the action rules:
nothing owed, a bet to call, a raise available, **no** raise available, and a
bet that costs the whole stack. The last two are where most bots break. Half
the probes also carry a field the bot cannot know, because tolerating unknown
fields is a rule and sending one is the only way to check it.

Every probe is built by the engine's own message builders, so what the bot
receives is what a real match sends. It exits non-zero on any failure, which
makes it usable as a build step. It judges protocol only, never strategy: a bot
that folds every hand passes with full marks.

It doubles as a quick look at *what* your bot does, since each line names the
action it chose. `action: river, raising impossible  fold` means it folded
queen-jack on a ten-high river board, for 500 into a pot of 5,000 — whether
that is the right answer is your business, but seeing the choice is often
enough to spot a sign error.

`make check-bots` runs it over every registered bot at once.

### The preflop equity table

How often does each starting hand win heads-up? The arena will measure it:

```sh
./target/release/holdem preflop-table            # all 169 classes, ranked
./target/release/holdem preflop-table --csv      # rank,hand,equity
```

Nothing is quoted from a chart — for every class it deals an opponent two
random cards, runs the board out, and scores both hands with the same evaluator
the showdown uses. `--samples <N>` sets the rollouts per class, so you can
watch the numbers converge; `--seed` picks the sample set.

It is there because several of the bots want a hand ranking and a measured one
beats a remembered one. **The best starting hand wins about 85% of the time and
the worst about 32%**, which is the whole dynamic range of a preflop decision.

### Things to try

A short, fully-specified match with no prompting:

```sh
./target/release/holdem --chips 1000 --sb 10 --bb 20 --hands 20 --seed 42
```

Just the result, no hand-by-hand narration:

```sh
./target/release/holdem --chips 20000 --hands 200 --quiet
```

**Starting chips matter more than the hand limit.** A match ends the moment one
bot busts, so deep stacks play longer — and with aggressive bots the difference
is drastic. With the two example bots at the default 50/100 blinds and a
200-hand cap:

| Starting chips | In big blinds | Hands actually played |
|---|---|---|
| 1,000 | 10 | 1 |
| 5,000 | 50 | 26 |
| 20,000 | 200 | 199 |

If a match ends suspiciously early, raise `--chips` or lower `--sb`/`--bb`.

The stack does more than set the length, though: **it changes which strategy is
correct.** Run the same tournament at 10 big blinds and at 100 and the
standings reshuffle — shoving every hand is close to right when there is one
bet left in the stack and ruinous when there are thirty. This is why the arena
asks for the stack rather than assuming one.

```sh
./target/release/holdem tournament --chips 1000  --seed 7   # ~10 bb
./target/release/holdem tournament --chips 10000 --seed 7   # ~100 bb
```

Replay a match exactly — every match prints the seed it used:

```sh
./target/release/holdem --chips 1000 --seed 1760990532518391000
```

Run your own bot against a house one:

```sh
./target/release/holdem --chips 10000 --bot "python3 my_bot.py" --bot java_nit
```

Play the same bot against itself. `py_caller` never raises, so every hand is
checked and called down to a showdown and the cards alone decide it — a pure
luck match, which is a good sanity check that nothing in the engine favours a
seat:

```sh
./target/release/holdem --chips 1000 --hands 10 --bot py_caller --bot py_caller
```

### If something goes wrong

| Symptom | Cause and fix |
|---|---|
| `unknown bot "..."` with a list of names | the name is not registered; the list it prints is what is available |
| `bot ... has not been built yet` | run the `make` line it names, or just `make` |
| `bot executable not found` with a *has not been built* hint | the same thing for a hand-written `--bot` command line |
| `bot executable not found` with a *current directory* hint | you are not in the repository root; `cd` there |
| `failed to launch python3 ...` | that runtime is not on your `PATH` |
| `warning: skipping <bot> (not built)` at the start of a tournament | that bot's runtime or build is missing; the rest still play |
| The match pauses for 20 s or more | a bot is slow or stuck; the engine waits out its deadline and time bank, then plays check-or-fold for it. Two misses in a row and it is disqualified. Shorten the wait with `--timeout`/`--time-bank` |
| The GUI window says *Cannot start the match* | the bot it names is missing or unbuilt; run `make` |
| The GUI build prints `lock file version 4 requires -Znext-lockfile-bump`, or `feature edition2024 is required` | your `cargo` is too old for the viewer. Use `make gui`, which finds one that is new enough |
| The GUI build prints `truncated or malformed archive` | an earlier build ran out of disk and left a partial `.rlib`; `cargo clean`, free space, rebuild |
| A bot has a high `viol` count | it is sending illegal actions. Run `holdem conformance --bot <it>`, which names the rule it is breaking |

Anything a bot writes to stderr is captured per match — never a protocol
violation, and the first place to look when debugging a bot:

```
runs/seed-<N>/<bot>.stderr                            one match
runs/tourney-<N>/<a>-vs-<b>-r<N>/<bot>.stderr         one match inside a tournament
```

`make clean-runs` throws the whole directory away.

### Writing your own bot

Read **`AGENT_SPEC.md`**. The short version: your program reads one JSON
object per line on stdin and writes one per line on stdout, answering `entry`
with `ready` and each `action_request` with an `action`. **Flush after every
reply** — a buffered line is indistinguishable from a bot that never answered.
`bots/py_caller/bot.py` is a complete working bot in about 40 lines of Python;
copy it and change `decide()`.

In Rust you have a second option: implement `holdem_agent::Agent` and run
in-process, with no pipe and no JSON at all. See
[`crates/holdem-bots/src/minimal.rs`](crates/holdem-bots/src/minimal.rs) and
[`bots/rs_minimal/README.md`](bots/rs_minimal/README.md) — the short answer on
which to pick is that the in-process binding buys speed and costs you isolation
and your choice of language, and that the engine cannot tell the difference
either way.

Then check it and point the engine at it:

```sh
./target/release/holdem conformance --bot "python3 my_bot.py"
./target/release/holdem --chips 10000 --bot "python3 my_bot.py" --bot java_nit
```

Once it works, give it a `bot.json` and it gets a name, appears in
`--list-bots`, and joins tournaments automatically — see **Registering a bot of
your own** in [`bots/README.md`](bots/README.md). Pick your sparring partner
with care: `java_nit` punishes a bot that bluffs too much, `rb_maniac` punishes
one that folds too much, and `py_caller` punishes nothing at all.

## The live GUI viewer

`crates/holdem-gui` draws a match as it happens. It is not a replay of a
recording: it runs a real match on a worker thread and paints the engine's own
events as they arrive. The channel between the two holds a single event, so
pausing the view backpressures the engine — it blocks rather than racing ahead,
and nothing is ever skipped.

### Building it

The viewer is **a separate workspace, deliberately excluded from the root one**
(see the comment in `Cargo.toml`). Its `eframe`/`egui` dependency tree needs a
far newer compiler than the engine, which targets Rust 1.75; keeping it out
means `cargo build` and `cargo test` at the root never drag the GUI in.

So there is one command for it, which finds a toolchain new enough and uses it:

```sh
make gui
```

Or build and immediately watch the six house bots play:

```sh
make watch
```

| | Needed for the GUI |
|---|---|
| Rust **1.89+** | the `eframe` 0.33 dependency tree |
| A graphical display | it opens a native OpenGL window (X11 or Wayland) |
| ~700 MB of disk | `crates/holdem-gui/target` after a release build |

#### Doing it by hand

`make gui` runs [`scripts/build-gui.sh`](scripts/build-gui.sh), which exists
because two things are easy to get wrong here. If your default `cargo` is
already 1.89 or newer, none of this applies — `cd crates/holdem-gui && cargo
build --release` is all it takes.

**A `cargo` that is too old does not say so clearly.** You get one of these
instead, and neither mentions the toolchain:

```
error: failed to parse lock file at: crates/holdem-gui/Cargo.lock
  lock file version 4 requires `-Znext-lockfile-bump`
```
```
feature `edition2024` is required
  ...that feature is not stabilized in this version of Cargo (1.75.0)
```

**Calling a newer `cargo` by path is not enough.** It still finds `rustc` on
your `PATH`, so on its own it drives the new cargo with the old compiler and
fails the same way. `RUSTC` has to be set too:

```sh
TC=~/.rustup/toolchains/1.95.0-x86_64-unknown-linux-gnu/bin
cd crates/holdem-gui && RUSTC=$TC/rustc $TC/cargo build --release
```

With `rustup` installed, `cargo +1.89 build --release` handles both for you —
after `rustup toolchain install 1.89`.

If disk space is tight — a quota'd home directory, say — put the build cache
somewhere else rather than letting it fail half-written:

```sh
CARGO_TARGET_DIR=/tmp/holdem-gui-target make gui
```

### Running it

It takes the same match options as the CLI, minus the prompting: `--chips`
defaults to 10,000 and the match starts immediately.

| Option | Default | |
|---|---|---|
| `--bot <name\|argv>` | the two examples | a registered bot by name, or a command line; repeatable, 2 to 6 seats |
| `--chips <N>` | 10000 | starting chips per bot |
| `--sb <N>` | 50 | small blind |
| `--bb <N>` | 100 | big blind |
| `--hands <N>` | 200 | hand limit; a match also ends when someone busts |
| `--seed <N>` | random | fixes the cards — same seed, same match |
| `--list-bots` | | list the registered bots and exit |
| `-h`, `--help` | | show this list |

Watch any line-up you like — the names mean the same thing here as on the
command line, because both front ends read the same registry:

```sh
./target/release/holdem-gui --chips 20000 --seed 42 --bot cpp_equity --bot js_lag
./target/release/holdem-gui --bot py_tight --bot java_nit --bot rb_maniac
```

The whole house line-up at once, which is the six-seat maximum:

```sh
./target/release/holdem-gui --chips 20000 \
    --bot cpp_equity --bot py_tight --bot js_lag \
    --bot java_nit --bot go_pushfold --bot rb_maniac
```

A six-handed match ends when five of them have busted, so give it a deep stack
if you want it to last — `--chips 20000` is 200 big blinds and runs a long
while. Turn the speed slider down to watch individual decisions; leave it high
to see stacks move.

#### No display? `make shot`

The viewer opens a real window, so over SSH without X forwarding it exits with
`neither WAYLAND_DISPLAY nor WAYLAND_SOCKET nor DISPLAY is set`. Two ways out.

**To interact with it,** reconnect with X forwarding — `ssh -X you@host`, or
`ssh -Y` if `-X` is refused — which needs an X server on the machine you are
sitting at (XQuartz on macOS, VcXsrv or X410 on Windows, already there on
Linux) and `X11Forwarding yes` on the server.

**To just see it,** render it headless:

```sh
make shot                 # the six house bots, to table.png
```

That is [`scripts/screenshot-gui.sh`](scripts/screenshot-gui.sh): it starts a
virtual X display, runs a real match on it for a few seconds, and photographs
the window. It takes the viewer's own options after a `--`, so you can frame
whatever you want:

```sh
./scripts/screenshot-gui.sh --out heads-up.png --after 20 \
    -- --chips 20000 --seed 42 --bot cpp_equity --bot py_tight
```

It needs `Xvfb` and ImageMagick's `import`, and it is not interactive — no
pausing, no stepping. For that, use X forwarding.

The felt lays out two to six seats, matching the engine's own cap. **Watching
your own bot is the fastest way to understand what it is doing wrong** — far
faster than reading a transcript, because the gold ring shows you exactly which
decision it was asked for and the `viol` counter ticks the moment it answers
badly.

Unlike the CLI, the viewer can be launched **from any directory**: it locates
the repository at compile time and resolves the registry and every bot path
against it. Each bot's stderr is captured in `runs/gui-seed-<N>/<bot>.stderr`.
If a bot is missing or unbuilt, the window says which and how to fix it instead
of opening a table.

### What you see

The top bar drives the pace:

| Control | |
|---|---|
| **Pause** / **Play** | pausing stops the engine mid-match; nothing is lost |
| **Step** | take exactly one event |
| **Finish hand** | run to the end of the current hand, then stop |
| **speed** | events per second, 0.5 to 120 on a logarithmic slider, default 6 |

alongside the hand number, the current street, and `MATCH OVER` when the match
has ended.

On the felt: the pot and the board in the middle, with the seats in two rows —
heads-up that is one bot at the bottom and one at the top, and at a fuller
table the first half of the seats spread along the bottom and the rest across
the top. Each seat shows its name — with `(BTN)` when it has the button —
its stack, its wager on this street, `ALL-IN` or `folded`, and a gold ring
while it is the bot being asked to act. Hole cards are face up while a bot is
live in the hand and face down once it folds, because a folded hand is mucked.

The right-hand panel carries the action feed — the same narration the CLI
prints — a chips-over-time chart, and each bot's stack with its running `viol`
count. That count is the one to watch while debugging a bot of your own: it
should stay at zero.

## Project record

CS 378 Agentic AI final project, by Thomas Pham and Chris Dipert. The proposal
is in `SPEC.md`; `PLAN.md` is the design worked out from it before any code.

### Starting point

The repository began empty. Its first commit, `9dd689d` (tagged `start`), is a
two-line README; everything else was written for this project, and nothing
comes from course homework. To see all of it:

```sh
git diff --stat start..main
```

### Reused libraries

None of them knows anything about poker. The hand evaluator, pot and side-pot
math, betting rules, wire protocol, clock and core allocation are all in this
repository.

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

**Chris Dipert** — the platform and the bots. The design (`PLAN.md`,
`AGENT_SPEC.md`), the agent contract, cards, deck, hand evaluator and pot math,
the wire protocol, the hand loop and betting rules, the subprocess and
in-process bindings, the command line, the bot registry, fixed stacks,
tournaments, the conformance checker, the preflop table, the GUI viewer, and
all nine bots. Commits `3179f4e` to `cc8be05`.

**Thomas Pham** — three things the proposal promised that the platform did not
yet do, and the tests behind them. Commits `dbccc94` to `d3bd2e7`.
- **The clock.** The 20 s deadline and time bank were sent to bots but never
  enforced, so a bot that stopped answering froze the match. Now every wait is
  bounded, late replies are discarded, and two misses in a row disqualify and
  kill the bot. Tests: `crates/holdem-engine/tests/clock.rs`.
- **Hands with known winners.** Scripted decks, and ten hands whose result is
  worked out by hand. They found a real bug in the pot code, now fixed
  (`5885e49`). Tests: `crates/holdem-engine/tests/known_hands.rs`.
- **CPU pinning.** One physical core per bot, planned from each machine's own
  CPU layout. Code: `crates/holdem-engine/src/affinity.rs`; tests:
  `crates/holdem-engine/tests/pinning.rs`.

### How we used coding agents

We both used Claude Code with Claude Opus; every commit after the first carries
its `Co-Authored-By` line.

**Thomas.** Claude read the repository and the proposal, found the gaps
between what was promised and what was built, and proposed a plan for each
step. Thomas chose what to build and settled the open decisions: disqualify a
bot after two missed deadlines in a row, rather than never or after the first;
build CPU pinning rather than only soften the documentation; plan cores from
each machine's layout rather than from `PLAN.md`'s fixed table. Claude wrote
the code and tests, and Thomas reviewed each step's diff before it went into
the pull request.

Agent output was checked against things outside the code: expected results
worked out by hand from the rules of poker, bugs planted on purpose to confirm
a test fails, and the kernel's own view of each bot's CPUs in
`/proc/<pid>/status`. That checking caught the agent's own mistakes as well as
the engine's: a test that expected "two pair" for K K A 9 7, which is one pair;
a test that checked a disqualified bot was dead only after the match, when the
point is that it dies at once; and a test gap where the command line could drop
the CPU plan while the report still claimed it.

**Chris.** *TODO(Chris): how you directed the agent, a decision that was yours
rather than its, and something it got wrong that you caught.*

### Demo and checks

Everything below runs from a fresh clone on a UT CS lab machine, with no
credentials, paid services or private data. The first `make` downloads the Rust
crates listed above from crates.io; nothing after that needs the network.

```sh
make              # build the engine and every bot
make test         # every test
make check-bots   # every bot through the protocol checker
```

A match, with the cards fixed so it replays exactly:

```sh
./target/release/holdem --chips 10000 --hands 50 --seed 42 --bot cpp_equity --bot java_nit
```

The clock, shortened to seconds. The first bot needs 1.5 s on its first two
decisions: the time bank saves the first, the second is a timeout. The second
bot never answers, and is disqualified after two misses:

```sh
./target/release/holdem --chips 10000 --hands 3 --seed 1 --timeout 1 --time-bank 2 \
    --bot "python3 crates/holdem-engine/tests/fixtures/slow_bot.py 1500,1500" --bot py_caller
./target/release/holdem --chips 10000 --hands 20 --seed 1 --timeout 1 --time-bank 2 --quiet \
    --bot "python3 crates/holdem-engine/tests/fixtures/hang_bot.py" --bot py_caller
```

Tests whose expected results come from outside the code — worked out by hand
in each test's comment:

```sh
cargo test --test known_hands
```

And one that catches a real bug. Put back the pot code from before the fix and
the odd-chip hand fails, because the engine reports two pots where there is
one; restore the fix and it passes:

```sh
git restore --source=5885e49~1 -- crates/holdem-core/src/pot.rs
cargo test --test known_hands odd_chip     # fails: left 2, right 1
git restore --source=HEAD -- crates/holdem-core/src/pot.rs
cargo test --test known_hands odd_chip     # passes
```

CPU pinning: the last line of every match report says which CPU each bot ran
on, and this checks it from the bots' side:

```sh
cargo test --test pinning
```

### Known limitations

- **An in-process Rust bot that loops forever hangs the match.** It runs on
  the engine's own thread, which cannot be interrupted; only subprocess bots
  are clocked. `rs_minimal` is the only in-process bot.
- **Writes to a bot are not time-limited.** A bot that stays alive but stops
  reading its input would block the engine once about 64 KB of messages queue
  up. The two-miss rule removes a bot that stops answering long before that.
- **Pinning is not exclusive, and not a wall.** Other users' processes can run
  on a bot's core, and a bot can widen its own affinity. Making either
  impossible needs root.
- **Not built from `PLAN.md`:** the evaluator benchmark (§5.2), the warmup pass
  and CPU-time logging (Addendum B), and match logs with replay (§6). `PLAN.md`
  is the design as first worked out, not a description of what exists.

## Layout

```
crates/holdem-agent    the public agent contract; the only crate a bot needs
crates/holdem-core     cards, deck, hand evaluator, pot and side-pot math
crates/holdem-engine   hand loop, betting rules, agent bindings, wire protocol
crates/holdem-registry reads bots/*/bot.json; shared by the CLI and the viewer
crates/holdem-bots     in-process Rust bots, and the native-or-subprocess seating
crates/holdem-cli      the `holdem` binary
crates/holdem-gui      the live viewer; its own workspace, see above
bots/                  the bots, one directory each; see bots/README.md
runs/                  captured bot stderr, one directory per match
```

## Tests

```sh
make test         # or: cargo test
make check-bots   # every bot through the protocol harness
```

`cargo test` covers hand-evaluator correctness, side-pot and chip-conservation
invariants, heads-up blind order, determinism from a seed, bot-registry
resolution, the conformance harness's own legality rules, and a suite of
deliberately misbehaving bots (malformed replies, mismatched ids, a bot that
exits mid-match) to show that bad behaviour is penalised rather than fatal.
`crates/holdem-engine/tests/clock.rs` covers the clock: a bot saved by its time
bank, a late reply that must be discarded, a bot that hangs, and one that never
finishes starting up.
`crates/holdem-engine/tests/known_hands.rs` deals scripted hands whose winner
is worked out by hand in each test's comment, not by the engine: kickers,
flush over straight, the ace-low wheel, a counterfeited pair, split pots, the
odd chip, and a short all-in that can win only the main pot.

`make check-bots` is the other half: it runs **[the conformance
harness](#checking-a-bot)** over every registered bot and exits non-zero if any
of them fails, so a broken bot is caught before it is ever dealt a hand.

A round robin is the broadest test, and the one that exercises the languages:

```sh
make tournament
```

Seventy-odd matches across six language runtimes plus the in-process binding,
in about a minute and a half. Every bot should finish with `viol` and `norm` at
zero and chip conservation `OK` in every match.

## Status

Implemented: the game loop and the JSON protocol, with the two-tier
invalid-action policy (unambiguous near-misses corrected, everything else
replaced by check-or-fold).

Also implemented: the clock. Subprocess bots are held to the 10-second startup
limit, the 20-second deadline, and the one-per-match 60-second time bank
(`AGENT_SPEC.md` §3); a bot that misses two decisions in a row is disqualified
and killed. In-process Rust bots are not clocked, because a call on the
engine's own thread cannot be interrupted.

Also implemented: CPU pinning (`AGENT_SPEC.md` §2.1). Each subprocess bot is
pinned to its own physical core, planned from the machine's CPU layout at the
start of every match, and the report says where each bot ran. It is not
exclusive — the lab machines are shared — and a match with more bots than fast
cores runs unpinned and says so.

Not implemented from `PLAN.md` Addendum B: the warmup pass before hand 1,
logging CPU time beside wall time, and a per-match host record.
