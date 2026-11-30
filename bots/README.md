# The bots

Nine bots live here, in seven languages. They exist for two different reasons,
and it is worth knowing which is which before you read one.

**Three are examples.** `py_caller` and `cpp_halfpot` are as short as a working
bot can be: copy one, change its decision function, and you have a bot.
`rs_minimal` is the same thing for the in-process Rust binding — no process, no
JSON — and is the only bot here with no source file in its own directory. None
of the three tries to play well.

**Six are the house line-up.** They play real, if simple, poker, and each one
is built around a *different idea* about what a poker decision is. That is the
point of them: the arena cannot tell a Ruby bot from a C++ one — nor, for that
matter, from a bot compiled into itself — so the only thing that distinguishes
these six is how each of them thinks.

| Bot | Language | The idea |
|---|---|---|
| `cpp_equity` | C++17 | Simulate the hand to the river thousands of times; bet in proportion to how often you win |
| `py_tight` | Python 3 | The same rollouts, plus a measured preflop table loaded at startup and a running profile of each opponent |
| `js_lag` | Node.js | Preflop *ranges* rather than numbers; postflop heuristics; bluff on a seeded coin flip |
| `java_nit` | Java | A fixed decision table. Play almost nothing, never bluff, be the control |
| `go_pushfold` | Go | Ask how *deep* the stacks are first. Shallow: all-in or fold. Deep: small pots at good prices |
| `rb_maniac` | Ruby | Raise. Raise again. Fold almost never |

Every one of them is a single source file with its strategy, and the
assumptions it makes where the brief was ambiguous, written at the top. Read
the header before the code.

And `rs_minimal`, the odd one out: see [`rs_minimal/README.md`](rs_minimal/README.md)
for what the in-process binding buys and what it costs.

## Running them

```sh
make                                 # engine + every compiled bot
./target/release/holdem --list-bots  # who is registered
make check-bots                      # all of them through the protocol harness
```

Any two of them, heads-up:

```sh
./target/release/holdem --chips 10000 --bot cpp_equity --bot java_nit
```

All of them, every pairing, both seats:

```sh
make tournament
```

See **[Tournaments](../README.md#tournaments)** in the main README for the
options and how to read the output.

Or watch them play, which is the quickest way to see how differently they
think:

```sh
make gui
./crates/holdem-gui/target/release/holdem-gui --bot cpp_equity --bot rb_maniac
```

Or `make watch` for all six at once.

The viewer reads this same registry, so a name means the same thing there. See
**[the live GUI viewer](../README.md#the-live-gui-viewer)** — it needs a newer
Rust than the engine does, which is why it builds separately.

## Three ways to value a hand

The interesting thing about the line-up is not which bot wins. It is that they
disagree about what the question *is*.

**Rollouts** — `cpp_equity`, `py_tight`. Deal the opponent random cards, run
the board out, count the wins. This needs no poker knowledge at all beyond "the
best five cards win", works identically on every street, and is the only method
here that is *correct* rather than approximate. It is also the only one that
costs real CPU time, and it answers a subtly wrong question: equity against a
random hand is not equity against the hand of someone who just raised twice.

Worth knowing before you spend your 20 seconds on it: **a couple of thousand
samples is enough.** That puts the estimate inside a percentage point, which is
finer than any betting threshold cares about: at six times the budget
`py_tight`'s equity estimates move by fractions of a percent, and six matches
came out chip-for-chip identical. Rollouts converge fast; the returns after
that are in the *model*, not the sample count.

**Ranges** — `js_lag`. Rank all 169 starting-hand classes once, then ask only
"what percentile is this?" This is how humans play preflop, it is free at
runtime, and it extends naturally to reasoning about what an opponent *holds*
rather than just what you hold. It stops working the moment there is a board.

**Tables** — `java_nit`, `go_pushfold`. Write the strategy down as rules.
Unbeatable on speed, trivially readable, and completely rigid: `java_nit` plays
the same at 200 big blinds deep as at 3, which is one reason it is the control
rather than a contender. `go_pushfold` is the same idea with the stack depth as
an input, which is most of the distance between a chart and a strategy.

And `rb_maniac` values nothing, which turns out to be a perfectly viable
strategy when the stacks are shallow enough.

## What the round robin shows

A full round robin — every pairing, both seats, stacks reset before every hand
so that each bot plays exactly the same number of them — bears out five things
about the poker.

**Aggression beats passivity, and it is not close.** The bots that bet finish
on top; `py_caller`, which never raises, finishes near the bottom. A bot that
only ever calls hands its opponent a free option on every street.

**But aggression has to be *selective*.** `rb_maniac` raises almost every hand
and finishes dead last at 100 big blinds deep, by a wider margin than anything
else loses by. Betting is not the edge — betting *the right hands* is, and a
bot with no idea which is which is the worst thing at the table.

**Stack depth changes the answer completely.** Shorten the stacks to ten big
blinds and `rb_maniac` goes from last to *first*, because shoving every hand is
close to correct when there is one bet left in the stack. Nothing else in this
repo makes the point as sharply: there is no "good play" independent of the
stack, which is why the arena asks for it rather than assuming one.

**Patience is not a strategy heads-up.** `java_nit` folds about nine hands in
ten and lands just below break-even against this field — losing without ever
playing a bad hand, because against one opponent folding means surrendering a
blind over and over. The same ranges would be far closer to right six-handed.
It is the cleanest demonstration here that correct-looking play can be losing
play.

**Folding a blind is the most expensive habit a bot can have.** Every losing
bot here lost the same way. `go_pushfold` was folding its small blind at
three-to-one because its "is this bet cheap" test compared the bet against the
pot instead of working out the price; fixing that one line moved it from last
place to the top half. `java_nit` folds it on purpose and pays for it. Nothing
else found in these bots cost as much.

Two things worth noticing beyond the ordering. The top three — the two Monte
Carlo bots and the range-based one — are **nearly even against each other**,
and earn their standings by beating the weak bots harder, not by beating each
other. And **across every match, every bot scored zero violations and zero
normalizations, with chip conservation holding in all of them.** That is the
bar for a bot — see `viol`/`norm` in the main README — and it is reachable in
any language.

### Measuring is harder than playing

The default format ends a match when somebody busts, which makes every result
±one stack. That is a terrible instrument, and it is worth knowing how
terrible before trusting any single number out of it.

A worked example from this repo. `py_tight` originally estimated preflop
strength with the Chen formula and now reads the measured equity table instead;
the Chen version undervalued every pocket pair by about fifteen points of
equity, which is the difference between raising tens and folding them. Against
each other:

| Format | Result |
|---|---|
| Default, 40 matches | the **old** version won, 22–18 |
| `--fixed-stacks`, 8,000 hands | the **new** version won by 26 bb/100 |

The first number is noise wearing a result's clothes. Forty coin flips land
22–18 all the time, and no amount of staring at it reveals which bot is better.

So: **compare bots with `--fixed-stacks`**, which resets the stacks before every
hand so nobody busts and the match plays its full length. See **[Measuring
properly](../README.md#measuring-properly---fixed-stacks)** in the main README.
Use the default bust format for watching a match, for stress-testing, and for
anything where "who ended up with the chips" is the question you actually have.

A second lesson from the same episode, for anyone tempted to tune: a component
being *more accurate* does not automatically make a bot *stronger*. The
thresholds around it were calibrated against the old component's bias, and
fixing one without revisiting the other can easily be a wash. Measure, do not
assume.

## The preflop equity table

`js_lag` and `py_tight` both rank starting hands by their measured heads-up
equity, and the arena will print that table for you:

```sh
./target/release/holdem preflop-table            # human-readable, ranked
./target/release/holdem preflop-table --csv      # rank,hand,equity
```

It is measured, not quoted: for each of the 169 classes it deals an opponent
two random cards, runs the board out, and scores both hands with the same
evaluator the showdown uses. `--samples` controls the rollouts per class and
shows you how far the numbers have converged.

Two facts from it worth knowing as a bot author. **The best starting hand wins
about 85% of the time and the worst about 32%** — the whole range of preflop
hand strength fits in that band, so a preflop decision is never close to a
certainty. And the ordering is *not* the folklore one: a small pocket pair sits
barely past the halfway mark, below hands most people would fold.

The table was cross-checked by computing it twice, with two separately written
hand evaluators — the engine's and the one inside `cpp_equity` — which agree on
every equity to within sampling noise and never disagree about a hand's rank by
more than a place or two.

A copy lives in `bots/shared/preflop_equity.csv`, regenerated with `make
preflop-table`, because reading it at `entry` beats pasting it into every bot
that wants it. See [`bots/shared/README.md`](shared/README.md) — and note the
pattern: **precompute at build time, load inside the startup budget, never
touch the disk during a hand.**

## Registering a bot of your own

The arena will run any command line:

```sh
./target/release/holdem --chips 10000 --bot "python3 my_bot.py" --bot java_nit
```

Give it a `bot.json` and it gets a name instead, shows up in `--list-bots`, and
joins tournaments automatically:

```
bots/my_bot/
├── bot.json
└── bot.py
```

```json
{
  "name": "my_bot",
  "language": "Python 3",
  "strategy": "One line. This is what --list-bots prints.",
  "run": ["python3", "bots/my_bot/bot.py"]
}
```

`name`, `language`, `strategy` and `run` are required; paths in `run` are
relative to the repository root, which is where the arena runs from. Then:

```sh
./target/release/holdem --bot my_bot --bot java_nit
```

If your bot needs compiling, add two optional fields and a `Makefile`:

```json
  "build": "make -C bots/my_bot",
  "requires": ["bots/my_bot/my_bot"]
```

`requires` lists files that must exist before the bot can run, and `build` is
the command printed when one of them is missing. They exist because `run` for a
JVM bot starts with `java`, which always exists, so nothing else can tell that
the bot was never compiled. A `Makefile` in the directory is picked up by
`make bots` with no further wiring — that is how the C++, Java and Go bots
build.

Registering also gets you into the viewer (`holdem-gui --bot my_bot`) and into
`make check-bots`, both of which read the same manifests.

The manifest is a convenience of the command-line arena and nothing more. The
engine only ever receives an argv, so there is nothing a manifest can declare
that gives a bot any advantage inside a match.

## When a bot misbehaves

Everything a bot writes to stderr is captured, per match, and is never a
protocol violation:

```
runs/seed-<N>/<bot>.stderr                              one match
runs/tourney-<N>/<a>-vs-<b>-r<N>/<bot>.stderr           one match inside a tournament
```

That is the first place to look. The second is the `viol` column of the report:
a non-zero count means the bot sent something illegal, and the engine replaced
it with check-or-fold. `AGENT_SPEC.md` §5.2 lists every way to earn one.

The third, and usually the fastest, is the conformance harness, which names the
rule instead of leaving you to infer it from a count:

```sh
./target/release/holdem conformance --bot my_bot
```

See **[Checking a bot](../README.md#checking-a-bot)** in the main README.
