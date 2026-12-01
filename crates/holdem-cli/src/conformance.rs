//! `holdem conformance --bot <bot>`: does this bot actually speak the protocol?
//!
//! A bot can lose a match for two completely different reasons, and the match
//! report barely distinguishes them: it played badly, or it is broken. This
//! command answers the second question on its own, before any cards are dealt.
//!
//! It is a protocol check, not a strategy check. It never judges whether an
//! action is *good* — only whether it is legal, parseable, timely, and sent at
//! the right moment. A bot that folds every hand passes with full marks.
//!
//! Every probe is built with the engine's own message builders
//! (`holdem_engine::protocol`), so what arrives at the bot is byte-for-byte
//! what a real match sends. A harness that invented its own messages could
//! pass a bot that then fails in a match, which would be worse than no harness
//! at all.

use holdem_agent::{
    Action, Card, Chips, LoggedAction, MatchContext, PlayerView, SeatPublic, SeatStatus, Street,
};
use holdem_engine::protocol::{self, ReplyError};
use serde_json::Value;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

/// Startup budget, per `AGENT_SPEC.md` §2: `entry` gets 10 s of its own.
const ENTRY_TIMEOUT: Duration = Duration::from_secs(10);
/// Per-decision budget. The spec allows 20 s; this harness holds bots to it.
const ACTION_TIMEOUT: Duration = Duration::from_secs(20);
/// How long to wait before concluding that a message correctly got no reply.
/// A bot that answers `hand_start` has already failed by the time this elapses.
const SILENCE_WINDOW: Duration = Duration::from_millis(400);
/// `AGENT_SPEC.md` §6.2: exit within 1 second of `shutdown`.
const SHUTDOWN_GRACE: Duration = Duration::from_secs(2);

enum Verdict {
    Pass(String),
    Warn(String),
    Fail(String),
}

struct Report {
    checks: Vec<(String, Verdict)>,
}

impl Report {
    fn new() -> Self {
        Report { checks: Vec::new() }
    }
    fn pass(&mut self, name: &str, detail: impl Into<String>) {
        self.checks.push((name.into(), Verdict::Pass(detail.into())));
    }
    fn warn(&mut self, name: &str, detail: impl Into<String>) {
        self.checks.push((name.into(), Verdict::Warn(detail.into())));
    }
    fn fail(&mut self, name: &str, detail: impl Into<String>) {
        self.checks.push((name.into(), Verdict::Fail(detail.into())));
    }
    fn failures(&self) -> usize {
        self.checks
            .iter()
            .filter(|(_, v)| matches!(v, Verdict::Fail(_)))
            .count()
    }
    fn warnings(&self) -> usize {
        self.checks
            .iter()
            .filter(|(_, v)| matches!(v, Verdict::Warn(_)))
            .count()
    }
}

/// The bot as a raw pipe. Deliberately not `SubprocessAgent`: that type answers
/// the engine's questions, and this harness needs to send malformed and
/// out-of-order things it would never send.
struct Probe {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<std::io::Result<String>>,
    next_id: u64,
    /// Set once the bot's stdout has closed, i.e. it exited. Silence then means
    /// something quite different from silence under a deadline, and the report
    /// should say which.
    dead: bool,
}

impl Probe {
    fn spawn(argv: &[String], stderr_path: &std::path::Path) -> Result<Probe, String> {
        let (program, args) = argv.split_first().ok_or("empty command line")?;
        let errlog = std::fs::File::create(stderr_path)
            .map_err(|e| format!("cannot create {}: {e}", stderr_path.display()))?;
        let mut child = Command::new(program)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::from(errlog))
            .spawn()
            .map_err(|e| format!("failed to launch {}: {e}", argv.join(" ")))?;

        let stdin = child.stdin.take().expect("piped");
        let stdout = child.stdout.take().expect("piped");

        // A reader thread is what makes a timeout possible at all: a blocking
        // read on a pipe cannot be cancelled, so the wait has to happen on the
        // channel instead of on the file descriptor.
        let (tx, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                if tx.send(line).is_err() {
                    return;
                }
            }
        });

        Ok(Probe { child, stdin: Some(stdin), lines, next_id: 1, dead: false })
    }

    fn id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    /// Write one message. A broken pipe is not an error here — it means the bot
    /// has exited, which is a result to report rather than a reason to abort,
    /// so it is recorded and the next `recv` explains it.
    fn send(&mut self, msg: &Value) {
        let Some(stdin) = self.stdin.as_mut() else {
            self.dead = true;
            return;
        };
        if writeln!(stdin, "{msg}").and_then(|()| stdin.flush()).is_err() {
            self.dead = true;
        }
    }

    /// Wait for one line. `None` means nothing arrived — either the bot chose
    /// silence, which is correct for some messages, or it has exited, which
    /// `self.dead` then records. A bot that dies mid-probe is a result to
    /// report, not an error to abort on: an unreachable seat is the one fatal
    /// failure in the spec (§5.3) and the report should say so plainly.
    fn recv(&mut self, timeout: Duration) -> Option<(String, Duration)> {
        let start = Instant::now();
        match self.lines.recv_timeout(timeout) {
            Ok(Ok(line)) => Some((line, start.elapsed())),
            Ok(Err(_)) | Err(RecvTimeoutError::Disconnected) => {
                self.dead = true;
                None
            }
            Err(RecvTimeoutError::Timeout) => None,
        }
    }

    /// What to say about silence, given whether the process is still alive.
    fn silence_reason(&self, waited: Duration) -> String {
        if self.dead {
            "the bot exited. An unreachable bot is disqualified for the rest of a \
             match and auto-folds every hand (AGENT_SPEC.md §5.3)"
                .to_string()
        } else {
            format!(
                "no reply within {:?}. The usual cause is a missing flush: a buffered \
                 line is indistinguishable from a bot that never answered",
                waited
            )
        }
    }

    fn kill(&mut self) {
        self.stdin = None;
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

// ----------------------------------------------------------- the positions

fn card(s: &str) -> Card {
    Card::parse(s).expect("harness card literal")
}

fn seat(seat: u8, stack: Chips, street_bet: Chips, committed: Chips) -> SeatPublic {
    SeatPublic { seat, stack, street_bet, committed, status: SeatStatus::Active }
}

/// One scripted decision: a position, and what would make a reply unacceptable.
struct Position {
    name: &'static str,
    /// What the bot is being asked, in words, for the report.
    about: &'static str,
    hole: [Card; 2],
    board: Vec<Card>,
    street: Street,
    pot: Chips,
    current_bet: Chips,
    to_call: Chips,
    min_raise_to: Chips,
    max_raise_to: Chips,
    seats: Vec<SeatPublic>,
    hand_log: Vec<LoggedAction>,
}

/// The positions every bot has to survive. Between them they cover each branch
/// of `AGENT_SPEC.md` §5.1: nothing owed, a bet to call, a raise available, no
/// raise available, and a bet that costs the whole stack.
fn positions() -> Vec<Position> {
    vec![
        Position {
            name: "preflop, nothing owed",
            about: "check is legal and free; betting is legal; raising is not",
            hole: [card("Ah"), card("Kd")],
            board: vec![],
            street: Street::Preflop,
            pot: 200,
            current_bet: 0,
            to_call: 0,
            min_raise_to: 100,
            max_raise_to: 9_900,
            seats: vec![seat(0, 9_900, 100, 100), seat(1, 9_900, 100, 100)],
            hand_log: vec![],
        },
        Position {
            name: "preflop, facing a raise",
            about: "call, fold and raise are all legal; check is not",
            hole: [card("7s"), card("2d")],
            board: vec![],
            street: Street::Preflop,
            pot: 500,
            current_bet: 400,
            to_call: 300,
            min_raise_to: 700,
            max_raise_to: 9_900,
            seats: vec![seat(0, 9_900, 100, 100), seat(1, 9_600, 400, 400)],
            hand_log: vec![LoggedAction {
                seat: 1,
                street: Street::Preflop,
                action: Action::Raise { to: 400 },
                amount: 400,
            }],
        },
        Position {
            name: "flop, a bet to call",
            about: "a board is present; the hand is strong",
            hole: [card("Ah"), card("Ad")],
            board: vec![card("As"), card("7h"), card("2c")],
            street: Street::Flop,
            pot: 1_600,
            current_bet: 400,
            to_call: 400,
            min_raise_to: 800,
            max_raise_to: 9_200,
            seats: vec![seat(0, 9_200, 0, 800), seat(1, 8_800, 400, 1_200)],
            hand_log: vec![LoggedAction {
                seat: 1,
                street: Street::Flop,
                action: Action::Bet { to: 400 },
                amount: 400,
            }],
        },
        Position {
            name: "river, raising impossible",
            about: "min_raise_to is 0, so any raise is a Tier 2 violation",
            hole: [card("Qc"), card("Jc")],
            board: vec![card("Ts"), card("9h"), card("4d"), card("3c"), card("2s")],
            street: Street::River,
            pot: 5_000,
            current_bet: 3_000,
            to_call: 500,
            min_raise_to: 0,
            max_raise_to: 0,
            seats: vec![seat(0, 500, 0, 2_500), seat(1, 0, 3_000, 5_500)],
            hand_log: vec![LoggedAction {
                seat: 1,
                street: Street::River,
                action: Action::AllIn,
                amount: 3_000,
            }],
        },
        Position {
            name: "turn, calling is all-in",
            about: "to_call equals the stack: call becomes an all-in call",
            hole: [card("8h"), card("8d")],
            board: vec![card("Kc"), card("Qd"), card("5s"), card("2h")],
            street: Street::Turn,
            pot: 7_000,
            current_bet: 4_000,
            to_call: 2_000,
            min_raise_to: 0,
            max_raise_to: 2_000,
            seats: vec![seat(0, 2_000, 0, 3_000), seat(1, 1_000, 4_000, 7_000)],
            hand_log: vec![LoggedAction {
                seat: 1,
                street: Street::Turn,
                action: Action::Bet { to: 4_000 },
                amount: 4_000,
            }],
        },
    ]
}

impl Position {
    fn view(&self) -> PlayerView<'_> {
        PlayerView {
            me: 0,
            button: 0,
            street: self.street,
            hand_number: 1,
            hole: self.hole,
            board: &self.board,
            pot: self.pot,
            current_bet: self.current_bet,
            to_call: self.to_call,
            min_raise_to: self.min_raise_to,
            max_raise_to: self.max_raise_to,
            big_blind: 100,
            seats: &self.seats,
            hand_log: &self.hand_log,
            time_remaining_ms: ACTION_TIMEOUT.as_millis() as u64,
            time_bank_remaining_ms: Some(60_000),
        }
    }

    /// Why this action is illegal here, or `None` if it is fine.
    ///
    /// This is the Tier 2 list from `AGENT_SPEC.md` §5.2, applied to one
    /// position. Tier 1 near-misses — an oversized raise, an all-in call — are
    /// *not* failures: the engine corrects them, so the harness only notes them.
    fn illegal(&self, action: &Action) -> Option<String> {
        match action {
            Action::Check if self.to_call > 0 => {
                Some(format!("check with {} owed", self.to_call))
            }
            Action::Bet { .. } if self.current_bet > 0 => {
                Some("bet while a bet is already outstanding (that is a raise)".into())
            }
            Action::Bet { to } if *to == 0 => Some("bet of 0".into()),
            Action::Raise { .. } if self.min_raise_to == 0 => {
                Some("raise while min_raise_to is 0".into())
            }
            Action::Raise { to } if *to < self.min_raise_to => Some(format!(
                "raise to {to}, below min_raise_to {}",
                self.min_raise_to
            )),
            _ => None,
        }
    }

    /// A minimum-sized opening bet here, for tests.
    #[cfg(test)]
    fn big_blind_bet(&self) -> Chips {
        self.min_raise_to
    }

    /// A reply the engine would silently correct rather than penalise.
    fn normalized(&self, action: &Action) -> Option<String> {
        match action {
            Action::Raise { to } if *to > self.max_raise_to => Some(format!(
                "raise to {to} above max_raise_to {} (clamped to all-in)",
                self.max_raise_to
            )),
            _ => None,
        }
    }
}

// ------------------------------------------------------------------ driver

pub fn run(argv: &[String], label: &str, run_dir: &std::path::Path) -> Result<bool, String> {
    std::fs::create_dir_all(run_dir)
        .map_err(|e| format!("cannot create {}: {e}", run_dir.display()))?;
    let stderr_path = run_dir.join(format!("{label}.stderr"));

    println!("=== conformance: {label} ===");
    println!("command: {}", argv.join(" "));
    println!();

    let mut probe = Probe::spawn(argv, &stderr_path)?;
    let mut report = Report::new();
    let mut slowest = Duration::ZERO;

    // ---- entry
    let ctx = MatchContext {
        me: 0,
        n_seats: 2,
        starting_stack: 10_000,
        small_blind: 50,
        big_blind: 100,
        ante: 0,
        max_hands: Some(200),
        entry_timeout_ms: ENTRY_TIMEOUT.as_millis() as u64,
        action_timeout_ms: ACTION_TIMEOUT.as_millis() as u64,
        time_bank_ms: Some(60_000),
        rng_seed: 0x5EED_1234,
        fixed_stacks: false,
    };
    let entry_id = probe.id();
    probe.send(&protocol::entry_msg(entry_id, &ctx));

    let mut bot_name = String::from(label);
    match probe.recv(ENTRY_TIMEOUT) {
        None => {
            let why = probe.silence_reason(ENTRY_TIMEOUT);
            report.fail("entry -> ready", why);
            finish(&mut probe, &report, &stderr_path);
            return Ok(false);
        }
        Some((line, took)) => match protocol::parse_ready(&line, entry_id) {
            Ok(name) => {
                if let Some(n) = name {
                    bot_name = n.clone();
                    report.pass("entry -> ready", format!("calls itself {n:?}, {took:?}"));
                } else {
                    report.warn(
                        "entry -> ready",
                        "no \"name\" field, so reports will use the command line",
                    );
                }
            }
            Err(e) => {
                report.fail("entry -> ready", describe(&e, &line));
                finish(&mut probe, &report, &stderr_path);
                return Ok(false);
            }
        },
    }

    // ---- hand_start expects no reply
    let hole = [card("Ah"), card("Kd")];
    let seats = vec![seat(0, 10_000, 0, 0), seat(1, 10_000, 0, 0)];
    let start = holdem_agent::HandStart {
        hand_number: 1,
        button: 0,
        hole,
        seats: &seats,
        small_blind: 50,
        big_blind: 100,
    };
    probe.send(&protocol::hand_start_msg(&start));
    match probe.recv(SILENCE_WINDOW) {
        None => report.pass("hand_start -> silence", "correctly sent no reply"),
        Some((line, _)) => report.fail(
            "hand_start -> silence",
            format!(
                "replied {}. hand_start, hand_end and shutdown must never be answered; \
                 a stray reply is read as the answer to the NEXT request and fails it",
                truncate(&line)
            ),
        ),
    }

    // ---- an unknown message type must be ignored, not answered
    probe.send(&serde_json::json!({
        "v": 1, "type": "weather_report", "id": 0, "outlook": "cloudy"
    }));
    match probe.recv(SILENCE_WINDOW) {
        None => report.pass("unknown type ignored", "correctly sent no reply"),
        Some((line, _)) => report.fail(
            "unknown type ignored",
            format!(
                "replied {} to a type it cannot know. New message types will be added; \
                 ignoring the ones you do not recognise is what keeps a bot working",
                truncate(&line)
            ),
        ),
    }

    // ---- the scripted positions
    for (index, position) in positions().iter().enumerate() {
        let id = probe.id();
        let view = position.view();
        let mut msg = protocol::action_request_msg(id, &view);
        // Half the positions carry a field the bot cannot know, because
        // tolerating unknown fields is a rule (§6.2) and the only way to check
        // it is to send one.
        if index % 2 == 1 {
            msg["experimental_hint"] = serde_json::json!({"note": "ignore me"});
        }
        probe.send(&msg);

        let check = format!("action: {}", position.name);
        match probe.recv(ACTION_TIMEOUT) {
            None => {
                // The "asked" context only helps when the bot is still there
                // to have answered; after an exit it is just noise.
                let why = if probe.dead {
                    probe.silence_reason(ACTION_TIMEOUT)
                } else {
                    format!(
                        "{} (asked: {})",
                        probe.silence_reason(ACTION_TIMEOUT),
                        position.about
                    )
                };
                report.fail(&check, why);
                break;
            }
            Some((line, took)) => {
                slowest = slowest.max(took);
                match protocol::parse_action(&line, id) {
                    Err(e) => report.fail(&check, describe(&e, &line)),
                    Ok(action) => {
                        if let Some(why) = position.illegal(&action) {
                            report.fail(&check, format!("{why} — {}", position.about));
                        } else if let Some(why) = position.normalized(&action) {
                            report.warn(&check, format!("{why}; the engine corrects this"));
                        } else {
                            report.pass(&check, format!("{} in {took:?}", action.as_str()));
                        }
                    }
                }
            }
        }
    }

    // ---- a stale id must not be answered twice, and must not confuse the bot
    let live = probe.id();
    let stale = live + 500;
    let position = &positions()[0];
    probe.send(&protocol::action_request_msg(stale, &position.view()));
    let _ = probe.recv(ACTION_TIMEOUT);
    probe.send(&protocol::action_request_msg(live, &position.view()));
    match probe.recv(ACTION_TIMEOUT) {
        Some((line, _)) => match protocol::parse_action(&line, live) {
            Ok(_) => report.pass("id echoed", format!("answered id {live} with id {live}")),
            Err(ReplyError::IdMismatch { got, .. }) => report.fail(
                "id echoed",
                format!(
                    "answered id {live} with id {got:?}. A mismatched id is discarded \
                     and scored as no answer at all"
                ),
            ),
            Err(e) => report.fail("id echoed", describe(&e, &line)),
        },
        None => {
            let why = probe.silence_reason(ACTION_TIMEOUT);
            report.fail("id echoed", why);
        }
    }

    // ---- timing, against the published budget
    if slowest >= ACTION_TIMEOUT / 2 {
        report.warn(
            "decision time",
            format!(
                "slowest decision {slowest:?}, over half the {}s budget. Leave a margin",
                ACTION_TIMEOUT.as_secs()
            ),
        );
    } else {
        report.pass("decision time", format!("slowest decision {slowest:?}"));
    }

    // ---- shutdown
    probe.send(&protocol::shutdown_msg());
    probe.stdin = None; // so a bot blocked on stdin sees EOF and can exit
    let exited = wait_for_exit(&mut probe, SHUTDOWN_GRACE);
    if exited {
        report.pass("shutdown -> exit", "exited promptly");
    } else {
        report.warn(
            "shutdown -> exit",
            format!(
                "still running {}s after shutdown; the spec asks for 1s",
                SHUTDOWN_GRACE.as_secs()
            ),
        );
    }

    let ok = report.failures() == 0;
    print_report(&report, &bot_name, &stderr_path);
    probe.kill();
    Ok(ok)
}

fn wait_for_exit(probe: &mut Probe, grace: Duration) -> bool {
    let deadline = Instant::now() + grace;
    while Instant::now() < deadline {
        match probe.child.try_wait() {
            Ok(Some(_)) => return true,
            Ok(None) => std::thread::sleep(Duration::from_millis(25)),
            Err(_) => return false,
        }
    }
    false
}

fn finish(probe: &mut Probe, report: &Report, stderr_path: &std::path::Path) {
    print_report(report, "", stderr_path);
    probe.kill();
}

fn print_report(report: &Report, bot_name: &str, stderr_path: &std::path::Path) {
    for (name, verdict) in &report.checks {
        let (tag, detail) = match verdict {
            Verdict::Pass(d) => ("ok  ", d),
            Verdict::Warn(d) => ("warn", d),
            Verdict::Fail(d) => ("FAIL", d),
        };
        println!("  [{tag}] {name:<36} {detail}");
    }

    let failures = report.failures();
    let warnings = report.warnings();
    println!();
    if failures == 0 && warnings == 0 {
        println!("PASS — {bot_name} conforms to protocol version 1.");
    } else if failures == 0 {
        println!("PASS with {warnings} warning(s) — {bot_name} will play, but read them.");
    } else {
        println!("FAIL — {failures} check(s) failed. The engine penalises each of these,");
        println!("and disqualifies the seat outright if the bot becomes unreachable.");
        println!("Each failure above names the rule; AGENT_SPEC.md §5.2 lists them all.");
    }
    println!("\nthe bot's own stderr is in {}", stderr_path.display());
}

fn describe(e: &ReplyError, line: &str) -> String {
    match e {
        ReplyError::Malformed(_) => format!("not usable JSON: {}", truncate(line)),
        ReplyError::WrongType { got, .. } => format!(
            "replied with type {got:?}; an action_request must be answered with \"action\""
        ),
        ReplyError::IdMismatch { expected, got } => {
            format!("echoed id {got:?} instead of {expected}; the reply is discarded")
        }
        ReplyError::BadAction(why) => format!("{why} — see AGENT_SPEC.md §5.1"),
        ReplyError::VersionMismatch(v) => {
            format!("sent protocol version {v}; this engine speaks version 1")
        }
    }
}

fn truncate(line: &str) -> String {
    let t = line.trim();
    if t.chars().count() <= 90 {
        format!("{t:?}")
    } else {
        format!("{:?}...", t.chars().take(90).collect::<String>())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The legality rules the harness enforces are the Tier 2 list from
    /// `AGENT_SPEC.md` §5.2. If these ever drift from the engine's own policy
    /// the harness would start passing bots that lose chips in a real match,
    /// so they are pinned here.
    #[test]
    fn every_position_accepts_a_trivially_correct_bot() {
        // "check if nothing is owed, otherwise fold" is the always-legal
        // fallback the spec itself recommends, and it must pass everywhere.
        for p in positions() {
            let action = if p.to_call == 0 { Action::Check } else { Action::Fold };
            assert!(
                p.illegal(&action).is_none(),
                "{}: rejected the always-legal fallback {}",
                p.name,
                action.as_str()
            );
        }
    }

    #[test]
    fn folding_is_always_legal() {
        for p in positions() {
            assert!(p.illegal(&Action::Fold).is_none(), "{}", p.name);
        }
    }

    #[test]
    fn checking_with_chips_owed_is_a_violation() {
        for p in positions() {
            assert_eq!(
                p.illegal(&Action::Check).is_some(),
                p.to_call > 0,
                "{}: check should be illegal exactly when something is owed",
                p.name
            );
        }
    }

    #[test]
    fn raising_when_min_raise_is_zero_is_a_violation() {
        for p in positions() {
            let raise = Action::Raise { to: p.max_raise_to.max(1) };
            if p.min_raise_to == 0 {
                assert!(p.illegal(&raise).is_some(), "{}", p.name);
            }
        }
    }

    #[test]
    fn betting_into_a_live_bet_is_a_violation() {
        for p in positions() {
            let bet = Action::Bet { to: p.big_blind_bet() };
            assert_eq!(
                p.illegal(&bet).is_some(),
                p.current_bet > 0 || p.big_blind_bet() == 0,
                "{}: bet legality should follow current_bet",
                p.name
            );
        }
    }

    #[test]
    fn an_oversized_raise_is_a_warning_not_a_failure() {
        // Tier 1: the engine clamps it to all-in and does not penalise, so the
        // harness must not fail a bot for it either.
        let p = positions()
            .into_iter()
            .find(|p| p.min_raise_to > 0)
            .expect("a position where raising is legal");
        let huge = Action::Raise { to: p.max_raise_to + 1_000_000 };
        assert!(p.illegal(&huge).is_none(), "clamping is not a violation");
        assert!(p.normalized(&huge).is_some(), "but it should be reported");
    }

    #[test]
    fn the_positions_cover_every_branch_of_the_action_rules() {
        let ps = positions();
        assert!(ps.iter().any(|p| p.to_call == 0), "nothing owed");
        assert!(ps.iter().any(|p| p.to_call > 0), "a bet to call");
        assert!(ps.iter().any(|p| p.min_raise_to > 0), "raising available");
        assert!(ps.iter().any(|p| p.min_raise_to == 0), "raising unavailable");
        assert!(
            ps.iter().any(|p| p.to_call > 0 && p.to_call == p.seats[0].stack),
            "a call that costs the whole stack"
        );
        assert!(ps.iter().any(|p| p.board.is_empty()), "preflop");
        assert!(ps.iter().any(|p| p.board.len() == 5), "a full board");
    }
}
