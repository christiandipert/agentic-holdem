# rs_minimal

The only bot here with no source file in this directory, because it has no
process of its own. It is compiled into the arena, and its code lives at
[`crates/holdem-bots/src/minimal.rs`](../../crates/holdem-bots/src/minimal.rs).

`AGENT_SPEC.md` §6.1 offers Rust authors an in-process binding: implement the
`Agent` trait and skip the pipe. This is the demonstration that the offer is
real — the same engine, the same rules, the same report, with no JSON anywhere.

A manifest asks for it with the `native:` marker instead of a command:

```json
  "run": ["native:minimal"]
```

and otherwise behaves like any other registered bot:

```sh
./target/release/holdem --chips 10000 --bot rs_minimal --bot py_caller
```

## When to choose this binding

**For speed, and only for speed.** No JSON, no pipe, no process — a few
microseconds per decision instead of a few hundred. Against a 20-second budget
that is a rounding error, so it matters to exactly one kind of bot: one that
intends to spend the whole budget searching and wants every cycle of it.

Against that you give up two things:

- **Isolation.** A subprocess bot that panics or exits loses its seat and the
  match carries on. An in-process bot that panics takes the arena down with it.
  That is why every bot here that is not demonstrating this binding is a
  subprocess, including the two Monte Carlo ones.
- **Your own language.** Obviously. The protocol exists so that the choice of
  language is yours; this binding is the one that takes it back.

There is no third difference. The rules, the penalties, the time limits and the
reporting are identical, and the engine cannot tell which binding a seat is
using — `holdem_engine::Seated` is implemented once for each and the hand loop
calls the same four methods either way.

`holdem conformance` has nothing to say about a bot like this and says so: the
`Agent` trait is checked by the compiler, so there is no wire format left to
get wrong.
