//! The clock: the per-decision deadline, the one-per-match time bank, and what
//! happens to a bot that stops answering (`AGENT_SPEC.md` §3).
//!
//! Two halves, because the clock is split across two layers:
//!
//! - **Policy**, owned by the table, is tested with a scripted seat that
//!   reports timeouts without waiting for anything. These run instantly and
//!   check the rules exactly: the bank is spent once and is gone, one miss is
//!   a penalty, two misses in a row are a disqualification.
//! - **Enforcement**, owned by the subprocess binding, is tested against real
//!   Python bots that sleep or hang, with the budgets shrunk from 20 s / 60 s
//!   to a fraction of a second so the suite stays fast.

use holdem_agent::{Action, Agent, MatchContext, PlayerView};
use holdem_engine::protocol::ReplyError;
use holdem_engine::{
    BotSpec, Fault, MatchConfig, MatchEvent, Native, Seated, SubprocessAgent, Table, Turn,
};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

// ------------------------------------------------------------------ helpers

/// Checks when it can and calls when it cannot. Never raises, never folds.
struct Caller;

impl Agent for Caller {
    fn name(&self) -> &str {
        "caller"
    }
    fn entry(&mut self, _: &MatchContext) {}
    fn on_action(&mut self, v: &PlayerView<'_>) -> Action {
        if v.to_call == 0 {
            Action::Check
        } else {
            Action::Call
        }
    }
}

/// How the scripted seat behaves on one decision. It reports what a real
/// binding would, given the budget in the view: a decision that overruns the
/// deadline opens the bank if there still is one, and times out if not.
#[derive(Clone, Copy, Debug)]
enum Step {
    /// Answers inside the deadline.
    Answer,
    /// Overruns the deadline but would finish inside the bank.
    Slow,
    /// Never answers.
    Miss,
    /// Answers in time with something unparseable.
    Garbage,
}

struct Scripted {
    steps: VecDeque<Step>,
    /// `time_bank_remaining_ms` from every view this seat was shown.
    banks_seen: Arc<Mutex<Vec<Option<u64>>>>,
    abandoned: Arc<AtomicBool>,
}

struct Probe {
    banks_seen: Arc<Mutex<Vec<Option<u64>>>>,
    abandoned: Arc<AtomicBool>,
}

fn scripted(steps: &[Step]) -> (Box<dyn Seated>, Probe) {
    let banks_seen = Arc::new(Mutex::new(Vec::new()));
    let abandoned = Arc::new(AtomicBool::new(false));
    let seat = Scripted {
        steps: steps.iter().copied().collect(),
        banks_seen: banks_seen.clone(),
        abandoned: abandoned.clone(),
    };
    (
        Box::new(seat),
        Probe {
            banks_seen,
            abandoned,
        },
    )
}

impl Seated for Scripted {
    fn name(&self) -> &str {
        "scripted"
    }
    fn entry(&mut self, _: &MatchContext) -> Result<(), Fault> {
        Ok(())
    }
    fn on_action(&mut self, v: &PlayerView<'_>) -> Turn {
        self.banks_seen
            .lock()
            .unwrap()
            .push(v.time_bank_remaining_ms);
        let has_bank = v.time_bank_remaining_ms.is_some();
        let legal = if v.to_call == 0 {
            Action::Check
        } else {
            Action::Call
        };
        let timeout = Fault::Timeout { waited_ms: 0 };
        match self.steps.pop_front().unwrap_or(Step::Answer) {
            Step::Answer => Turn::on_time(Ok(legal)),
            Step::Slow if has_bank => Turn {
                reply: Ok(legal),
                used_bank: true,
            },
            Step::Slow => Turn::on_time(Err(timeout)),
            Step::Miss => Turn {
                reply: Err(timeout),
                used_bank: has_bank,
            },
            Step::Garbage => Turn::on_time(Err(Fault::Protocol(ReplyError::Malformed("x".into())))),
        }
    }
    fn abandon(&mut self) {
        self.abandoned.store(true, Ordering::SeqCst);
    }
}

const HANDS: u32 = 20;

fn policy_cfg() -> MatchConfig {
    MatchConfig {
        starting_stack: 10_000,
        max_hands: Some(HANDS),
        seed: 77,
        ..MatchConfig::default()
    }
}

/// Seat 0 follows the script, seat 1 just calls.
fn play_script(steps: &[Step]) -> (Table, Probe) {
    let (seat, probe) = scripted(steps);
    let agents: Vec<Box<dyn Seated>> = vec![seat, Box::new(Native(Caller))];
    let mut t = Table::new(policy_cfg(), agents);
    t.run();
    assert_eq!(t.stack(0) + t.stack(1), 20_000, "chips conserved");
    (t, probe)
}

// ------------------------------------------------------------------ policy

#[test]
fn a_slow_answer_spends_the_bank_and_is_not_penalised() {
    let (t, probe) = play_script(&[Step::Slow]);

    assert!(t.stats[0].bank_used);
    assert_eq!(t.stats[0].timeouts, 0);
    assert_eq!(
        t.stats[0].violations, 0,
        "an answer inside the bank is a clean answer"
    );
    assert_eq!(t.hands_played, HANDS);

    // The bot is shown the bank until it opens it, and never again after.
    let seen = probe.banks_seen.lock().unwrap();
    assert_eq!(seen[0], Some(60_000));
    assert!(seen.len() > 1, "the bot should have been asked again");
    assert!(
        seen[1..].iter().all(Option::is_none),
        "the bank is one per match: {seen:?}"
    );
}

#[test]
fn the_bank_does_not_stack() {
    // The second overrun finds no bank left, so it is a timeout.
    let (t, probe) = play_script(&[Step::Slow, Step::Slow]);

    assert!(t.stats[0].bank_used);
    assert_eq!(t.stats[0].timeouts, 1);
    assert_eq!(t.stats[0].violations, 1);
    assert!(
        !probe.abandoned.load(Ordering::SeqCst),
        "one miss is not a disqualification"
    );
    assert_eq!(t.hands_played, HANDS);
}

#[test]
fn one_miss_is_a_penalty_not_a_disqualification() {
    let (t, probe) = play_script(&[Step::Miss]);

    assert_eq!(t.stats[0].timeouts, 1);
    assert_eq!(
        t.stats[0].violations, 1,
        "the miss is replaced by check-or-fold"
    );
    assert!(
        t.stats[0].bank_used,
        "the bank opened while the engine kept waiting"
    );
    assert!(!probe.abandoned.load(Ordering::SeqCst));
    assert_eq!(t.hands_played, HANDS, "the match plays on");
}

#[test]
fn two_misses_in_a_row_disqualify_the_seat() {
    let (t, probe) = play_script(&[Step::Miss, Step::Miss]);

    assert_eq!(t.stats[0].timeouts, 2);
    assert!(
        probe.abandoned.load(Ordering::SeqCst),
        "the bot must be stopped"
    );
    assert_eq!(
        probe.banks_seen.lock().unwrap().len(),
        2,
        "a disqualified seat is never asked again"
    );
    assert!(
        t.hands_played < HANDS,
        "with one live seat left the match ends early"
    );
}

#[test]
fn an_answer_between_misses_resets_the_count() {
    let (t, probe) = play_script(&[Step::Miss, Step::Answer, Step::Miss, Step::Answer]);

    assert_eq!(t.stats[0].timeouts, 2);
    assert!(
        !probe.abandoned.load(Ordering::SeqCst),
        "the misses were not consecutive"
    );
    assert_eq!(t.hands_played, HANDS);
}

#[test]
fn a_bad_answer_still_counts_as_an_answer() {
    // Garbage is penalised on its own, but it proves the bot is responding.
    let (t, probe) = play_script(&[Step::Miss, Step::Garbage, Step::Miss]);

    assert_eq!(t.stats[0].timeouts, 2);
    assert_eq!(t.stats[0].violations, 3);
    assert!(!probe.abandoned.load(Ordering::SeqCst));
    assert_eq!(t.hands_played, HANDS);
}

// ------------------------------------------------------------- enforcement

fn fixture(name: &str) -> String {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
        .to_str()
        .unwrap()
        .to_string()
}

fn py_caller() -> String {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../bots/py_caller/bot.py")
        .to_str()
        .unwrap()
        .to_string()
}

fn stderr_path(test: &str, bot: &str) -> PathBuf {
    let dir = std::env::temp_dir().join("holdem-tests").join(test);
    std::fs::create_dir_all(&dir).unwrap();
    dir.join(format!("{bot}.stderr"))
}

fn spawn(test: &str, bot: &str, argv: &[&str]) -> Box<dyn Seated> {
    let spec = BotSpec::new(bot, argv);
    Box::new(SubprocessAgent::spawn(&spec, &stderr_path(test, bot)).expect("spawn bot"))
}

/// Budgets small enough for a test, with a wide margin either side of every
/// sleep in the fixtures so a busy machine does not flip a result.
fn clock_cfg(hands: u32, action_ms: u64, bank_ms: u64) -> MatchConfig {
    MatchConfig {
        starting_stack: 10_000,
        max_hands: Some(hands),
        seed: 4242,
        action_timeout_ms: action_ms,
        time_bank_ms: Some(bank_ms),
        ..MatchConfig::default()
    }
}

/// The pid a fixture printed as its first line of stderr.
fn fixture_pid(test: &str, bot: &str) -> u32 {
    let text = std::fs::read_to_string(stderr_path(test, bot)).unwrap();
    text.lines()
        .next()
        .and_then(|l| l.trim().parse().ok())
        .expect("fixture prints its pid")
}

fn alive(pid: u32) -> bool {
    std::path::Path::new(&format!("/proc/{pid}")).exists()
}

/// Watch for the seat being disqualified, and record at that moment whether
/// the fixture's process still exists. Checking after the match is not
/// enough: the end-of-match shutdown kills a stuck bot too, so a seat that
/// was disqualified but left running would pass — and would have been
/// burning a core for the rest of the match.
fn alive_when_disqualified(
    test: &'static str,
    bot: &'static str,
) -> (impl FnMut(&MatchEvent) + Send, Arc<Mutex<Option<bool>>>) {
    let seen = Arc::new(Mutex::new(None));
    let out = seen.clone();
    let observer = move |ev: &MatchEvent| {
        if let MatchEvent::SeatDisqualified { seat: 0, .. } = ev {
            *out.lock().unwrap() = Some(alive(fixture_pid(test, bot)));
        }
    };
    (observer, seen)
}

#[test]
fn a_slow_bot_is_saved_by_its_time_bank() {
    // 500 ms deadline, 700 ms bank. The first decision takes 900 ms: past the
    // deadline, inside the bank.
    let agents = vec![
        spawn(
            "saved",
            "slow",
            &["python3", &fixture("slow_bot.py"), "900"],
        ),
        spawn("saved", "py_caller", &["python3", &py_caller()]),
    ];
    let mut t = Table::new(clock_cfg(5, 500, 700), agents);
    t.run();

    assert!(t.stats[0].bank_used, "the answer came after the deadline");
    assert_eq!(t.stats[0].timeouts, 0);
    assert_eq!(
        t.stats[0].violations, 0,
        "and inside the bank, so it counts"
    );
    assert_eq!(t.hands_played, 5);
    assert_eq!(t.stack(0) + t.stack(1), 20_000);
}

#[test]
fn a_late_reply_is_discarded_not_applied_to_the_next_request() {
    // Decision 1 takes 900 ms and spends the bank. Decision 2 takes 700 ms with
    // no bank left, so the engine gives up at 500 ms and folds for it. The bot
    // still sends its answer to decision 2 — and it is sitting in the pipe when
    // the engine waits on decision 3. It must be recognised by its id and
    // dropped: read as the answer to decision 3 it would be a second
    // violation, and decision 3's real answer would be lost.
    let agents = vec![
        spawn(
            "late",
            "slow",
            &["python3", &fixture("slow_bot.py"), "900,700"],
        ),
        spawn("late", "py_caller", &["python3", &py_caller()]),
    ];
    let mut t = Table::new(clock_cfg(5, 500, 700), agents);
    t.run();

    assert!(t.stats[0].bank_used);
    assert_eq!(t.stats[0].timeouts, 1, "decision 2 timed out");
    assert_eq!(t.stats[0].violations, 1, "and nothing else was penalised");
    assert_eq!(t.hands_played, 5, "one miss is not a disqualification");
    assert_eq!(t.stack(0) + t.stack(1), 20_000);
}

#[test]
fn a_bot_that_stops_answering_is_disqualified_and_killed() {
    // Without enforcement this test never finishes: the engine blocks forever
    // on the first decision.
    let started = Instant::now();
    let agents = vec![
        spawn("hang", "hang", &["python3", &fixture("hang_bot.py")]),
        spawn("hang", "py_caller", &["python3", &py_caller()]),
    ];
    let (observer, alive_then) = alive_when_disqualified("hang", "hang");
    let mut t = Table::new(clock_cfg(50, 300, 300), agents).with_observer(Box::new(observer));
    t.run();
    let took = started.elapsed();

    assert_eq!(t.stats[0].timeouts, 2, "two misses, then the seat is gone");
    assert!(
        t.stats[0].bank_used,
        "the first miss waited through the bank"
    );
    assert!(t.hands_played < 50, "the match ends once one seat is left");
    assert_eq!(t.stack(0) + t.stack(1), 20_000);
    // 300 + 300 for the first miss, 300 for the second, and no waiting on a
    // bot that will never exit by itself.
    assert!(took < Duration::from_secs(5), "took {took:?}");
    assert_eq!(
        *alive_then.lock().unwrap(),
        Some(false),
        "the hung bot must be killed when it is disqualified, not left running until the match ends"
    );
}

#[test]
fn a_bot_that_never_sends_ready_is_disqualified_at_entry() {
    let started = Instant::now();
    let agents = vec![
        spawn(
            "noready",
            "no_ready",
            &["python3", &fixture("no_ready_bot.py")],
        ),
        spawn("noready", "py_caller", &["python3", &py_caller()]),
    ];
    let cfg = MatchConfig {
        entry_timeout_ms: 500,
        ..clock_cfg(10, 300, 300)
    };
    let (observer, alive_then) = alive_when_disqualified("noready", "no_ready");
    let mut t = Table::new(cfg, agents).with_observer(Box::new(observer));
    t.run();
    let took = started.elapsed();

    assert_eq!(
        t.hands_played, 0,
        "a seat that never started cannot be dealt in"
    );
    assert_eq!(t.stack(0) + t.stack(1), 20_000);
    assert!(took < Duration::from_secs(5), "took {took:?}");
    assert_eq!(
        *alive_then.lock().unwrap(),
        Some(false),
        "the bot must be killed when it is disqualified, not left running"
    );
}
