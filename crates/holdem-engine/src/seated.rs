//! The seam between the table and whatever is actually making decisions.
//!
//! `holdem_agent::Agent` is infallible by design: a native Rust bot always
//! returns an `Action`. A bot behind a pipe can instead fail to answer at all,
//! or answer too late, so the table talks to this slightly wider interface and
//! both bindings implement it.
//!
//! The clock is split down the middle. The *table* owns the policy: how long a
//! decision may take, whether the seat still has its time bank, and what
//! happens to a seat that keeps missing its deadline. The *binding* owns the
//! enforcement: it is told the budget through the same `PlayerView` the bot
//! sees, waits no longer than that, and reports whether it had to open the
//! bank. That way the numbers a bot is shown are exactly the numbers it is
//! held to.

use holdem_agent::{Action, Agent, HandResult, HandStart, MatchContext, PlayerView};

/// A bot that could not be consulted, as opposed to one that answered badly.
#[derive(Debug, Clone)]
pub enum Fault {
    /// Answered, but the answer was unusable. Penalised; the bot stays seated.
    Protocol(crate::protocol::ReplyError),
    /// No answer inside the time allowed, bank included if it had one.
    /// Penalised; whether the seat survives is the table's decision.
    Timeout { waited_ms: u64 },
    /// Unreachable: the process exited or the pipe closed. The seat is
    /// disqualified and auto-folds for the rest of the match.
    Dead(String),
}

impl std::fmt::Display for Fault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Fault::Protocol(e) => write!(f, "{e}"),
            Fault::Timeout { waited_ms } => write!(f, "no answer after {waited_ms} ms"),
            Fault::Dead(m) => write!(f, "unreachable: {m}"),
        }
    }
}

impl Fault {
    /// Whether this fault removes the bot from the match for good.
    pub fn is_fatal(&self) -> bool {
        matches!(self, Fault::Dead(_))
    }
}

/// The result of asking a seat for a decision.
#[derive(Debug)]
pub struct Turn {
    pub reply: Result<Action, Fault>,
    /// The normal deadline passed and the time bank was opened to keep
    /// waiting. True whether or not an answer then arrived inside the bank:
    /// either way the bank is spent.
    pub used_bank: bool,
}

impl Turn {
    /// A decision that arrived inside the normal deadline.
    pub fn on_time(reply: Result<Action, Fault>) -> Self {
        Turn { reply, used_bank: false }
    }
}

/// What the table requires of a seat, regardless of binding.
///
/// `Send` so a whole match can be moved onto a worker thread, which is how the
/// GUI runs a live match without blocking its own render loop.
pub trait Seated: Send {
    fn name(&self) -> &str;
    /// Must give up after `ctx.entry_timeout_ms` (0 means no limit).
    fn entry(&mut self, ctx: &MatchContext) -> Result<(), Fault>;
    /// Must give up after `view.time_remaining_ms`, plus
    /// `view.time_bank_remaining_ms` if that is `Some` (0 means no limit).
    fn on_action(&mut self, view: &PlayerView<'_>) -> Turn;
    fn on_hand_start(&mut self, _start: &HandStart<'_>) -> Result<(), Fault> {
        Ok(())
    }
    fn on_hand_end(&mut self, _result: &HandResult) -> Result<(), Fault> {
        Ok(())
    }
    /// The match is over: say goodbye and release the bot.
    fn shutdown(&mut self) {}
    /// The seat has been disqualified: stop the bot now, without waiting for
    /// it to agree. A bot that has stopped answering will not answer this.
    fn abandon(&mut self) {}
}

/// Adapts an in-process Rust `Agent` to `Seated`. It can never fault.
///
/// It is also not clocked. A function call on the engine's own thread cannot
/// be interrupted, and a native bot that loops forever hangs the match; the
/// fix would be a worker thread per bot (`PLAN.md` §4.2), and even that could
/// only abandon a stuck bot, never stop it. Every bot that needs isolation
/// runs as a subprocess, which is clocked.
pub struct Native<A: Agent>(pub A);

impl<A: Agent> Seated for Native<A> {
    fn name(&self) -> &str {
        self.0.name()
    }
    fn entry(&mut self, ctx: &MatchContext) -> Result<(), Fault> {
        self.0.entry(ctx);
        Ok(())
    }
    fn on_action(&mut self, view: &PlayerView<'_>) -> Turn {
        Turn::on_time(Ok(self.0.on_action(view)))
    }
    fn on_hand_start(&mut self, start: &HandStart<'_>) -> Result<(), Fault> {
        self.0.on_hand_start(start);
        Ok(())
    }
    fn on_hand_end(&mut self, result: &HandResult) -> Result<(), Fault> {
        self.0.on_hand_end(result);
        Ok(())
    }
    fn shutdown(&mut self) {
        self.0.shutdown();
    }
}
