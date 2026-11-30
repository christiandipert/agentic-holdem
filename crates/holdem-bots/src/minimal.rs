//! `rs_minimal` - the Rust binding, in about as little code as it takes.
//!
//! Strategy, in full: check when it is free, call when the price is right, and
//! fold otherwise.
//!
//! This exists to be copied. It is the in-process counterpart of
//! `bots/py_caller/bot.py`: the shortest thing that is a complete, correct bot,
//! so that the whole of `AGENT_SPEC.md` §6.1 can be read off one short file.
//! There is no JSON here, no parsing, and no flushing to forget - the engine
//! hands over a `PlayerView` and takes back an `Action`.
//!
//! What it demonstrates:
//!
//!   * `entry`, where all slow setup belongs. There is none to do here, so it
//!     just records the table it was given - and records it rather than
//!     hardcoding it, because the operator chooses the stack at run time.
//!   * `on_action`, the only method that has to produce something. Note that
//!     the three numbers the view carries - `to_call`, `min_raise_to`,
//!     `max_raise_to` - are enough to pick a legal action with no knowledge of
//!     poker's rules at all.
//!   * `on_hand_end`, the optional hook, and the only place an opponent's cards
//!     are ever visible. Nothing is tracked across hands for you (§4.4), so
//!     this is where a bot that wants history accumulates it.
//!
//! What it deliberately does not do: raise, bluff, or think about its cards.
//! It is a floor to build on, not an opponent. For a bot that plays, read the
//! six in `bots/`.

use holdem_agent::{Action, Agent, Chips, HandResult, MatchContext, PlayerView};

#[derive(Default)]
pub struct Minimal {
    big_blind: Chips,
    /// Hands that reached a showdown, counted only to exercise `on_hand_end`.
    showdowns: u32,
}

impl Agent for Minimal {
    fn name(&self) -> &str {
        "rs_minimal"
    }

    fn entry(&mut self, ctx: &MatchContext) {
        // Read the table rather than assuming one: the starting stack and the
        // blinds are chosen when the match is started, not when this is
        // compiled (AGENT_SPEC.md §7.5).
        self.big_blind = ctx.big_blind;
        self.showdowns = 0;
    }

    fn on_action(&mut self, v: &PlayerView<'_>) -> Action {
        if v.to_call == 0 {
            // Always legal when nothing is owed, and never a violation.
            return Action::Check;
        }

        // The price of continuing, as the share of the final pot it costs.
        // Calling two big blinds into a pot of twenty is cheap; calling twenty
        // into a pot of two is not, whatever the cards say.
        let price = v.to_call as f64 / (v.pot + v.to_call) as f64;
        if price <= 0.25 {
            // `to_call` arrives clamped to this bot's stack, so a call is
            // always affordable and never needs an amount (§5.1).
            Action::Call
        } else {
            Action::Fold
        }
    }

    fn on_hand_end(&mut self, result: &HandResult) {
        // `revealed` is empty unless the hand actually reached a showdown - a
        // pot won by everyone folding reveals nothing, exactly as at a table.
        if !result.revealed.is_empty() {
            self.showdowns += 1;
        }
    }

    fn shutdown(&mut self) {
        eprintln!("rs_minimal: {} showdowns seen", self.showdowns);
    }
}
