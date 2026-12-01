//! Binding 2: a bot as a child process speaking JSON lines.
//!
//! Every wait on the bot is bounded. A reader thread owns the bot's stdout and
//! forwards each line over a channel, so the engine waits on the channel with
//! a timeout instead of blocking in `read_line` — the only way to stop waiting
//! on a pipe that never produces another byte. The budgets come from the
//! messages themselves: `entry_timeout_ms` for the handshake, and
//! `time_remaining_ms` plus `time_bank_remaining_ms` for a decision
//! (`AGENT_SPEC.md` §3), so the bot is held to exactly what it was told.
//!
//! A reply that arrives after the engine gave up on it is still sitting in the
//! pipe when the next request goes out. It carries the old request's id, and
//! is discarded rather than read as the answer to a question it never saw.

use crate::protocol::{self, ReplyError};
use crate::seated::{Fault, Seated, Turn};
use holdem_agent::{HandResult, HandStart, MatchContext, PlayerView};
use serde_json::Value;
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

/// How long a bot gets to exit by itself after `shutdown` before it is killed.
const SHUTDOWN_GRACE: Duration = Duration::from_secs(2);

/// How to launch a bot.
#[derive(Clone, Debug)]
pub struct BotSpec {
    /// Name used in reports until the bot tells us its own in `ready`.
    pub name: String,
    /// Program and arguments, e.g. `["python3", "bots/py_caller/bot.py"]`.
    pub argv: Vec<String>,
    pub cwd: Option<String>,
    /// Pin the bot, and everything it starts, to this logical CPU. Chosen by
    /// `affinity::plan`; `None` runs it wherever the scheduler likes.
    pub cpu: Option<usize>,
}

impl BotSpec {
    pub fn new(name: &str, argv: &[&str]) -> Self {
        BotSpec {
            name: name.to_string(),
            argv: argv.iter().map(|s| s.to_string()).collect(),
            cwd: None,
            cpu: None,
        }
    }
}

/// What the reader thread hands over: one line, or the reason there will be
/// no more.
enum Line {
    Text(String),
    Closed(String),
}

pub struct SubprocessAgent {
    name: String,
    child: Option<Child>,
    stdin: Option<ChildStdin>,
    lines: Receiver<Line>,
    next_id: u64,
    /// Set once the bot becomes unreachable, so we stop attempting I/O.
    dead: Option<String>,
}

/// A budget in milliseconds, where 0 means no limit.
fn budget(ms: u64) -> Option<Duration> {
    (ms > 0).then(|| Duration::from_millis(ms))
}

fn elapsed_ms(since: Instant) -> u64 {
    since.elapsed().as_millis() as u64
}

/// The reader thread. It ends when the bot closes stdout — which killing the
/// bot does — or when the agent is dropped and nobody is listening.
fn read_lines(stdout: ChildStdout, tx: Sender<Line>) {
    let mut reader = BufReader::new(stdout);
    loop {
        let mut line = String::new();
        let msg = match reader.read_line(&mut line) {
            Ok(0) => Line::Closed("process closed its stdout (exited?)".into()),
            Ok(_) => Line::Text(line),
            Err(e) => Line::Closed(format!("read failed ({e})")),
        };
        let last = matches!(msg, Line::Closed(_));
        if tx.send(msg).is_err() || last {
            return;
        }
    }
}

impl SubprocessAgent {
    /// Spawn the bot. `stderr_path` captures the bot's own logging; writing to
    /// stderr is never a protocol violation.
    pub fn spawn(spec: &BotSpec, stderr_path: &Path) -> std::io::Result<Self> {
        let (program, args) = spec
            .argv
            .split_first()
            .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "empty argv"))?;

        let errlog = std::fs::File::create(stderr_path)?;
        let mut cmd = Command::new(program);
        cmd.args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::from(errlog));
        if let Some(cwd) = &spec.cwd {
            cmd.current_dir(cwd);
        }

        // Pin in the child between fork and exec, so the bot never runs a
        // single instruction anywhere else. Affinity is inherited, so this
        // covers every thread and process the bot itself starts.
        #[cfg(unix)]
        if let Some(cpu) = spec.cpu {
            use std::os::unix::process::CommandExt;
            // SAFETY: pin_current is one system call on a stack value; it
            // neither allocates nor locks, which is what pre_exec requires.
            unsafe {
                cmd.pre_exec(move || crate::affinity::pin_current(cpu));
            }
        }
        let mut child = cmd.spawn().map_err(|e| match spec.cpu {
            Some(cpu) => std::io::Error::new(e.kind(), format!("{e} (pinned to cpu{cpu})")),
            None => e,
        })?;
        let stdin = child.stdin.take().expect("piped");
        let stdout = child.stdout.take().expect("piped");

        let (tx, lines) = mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name(format!("reader:{}", spec.name))
            .spawn(move || read_lines(stdout, tx));
        if let Err(e) = spawned {
            let _ = child.kill();
            let _ = child.wait();
            return Err(e);
        }

        Ok(SubprocessAgent {
            name: spec.name.clone(),
            child: Some(child),
            stdin: Some(stdin),
            lines,
            next_id: 1,
            dead: None,
        })
    }

    fn send(&mut self, msg: &Value) -> Result<(), Fault> {
        if let Some(why) = &self.dead {
            return Err(Fault::Dead(why.clone()));
        }
        let stdin = self.stdin.as_mut().ok_or_else(|| Fault::Dead("no stdin".into()))?;
        let line = format!("{msg}\n");
        stdin
            .write_all(line.as_bytes())
            .and_then(|_| stdin.flush())
            .map_err(|e| {
                let why = format!("write failed ({e})");
                self.dead = Some(why.clone());
                Fault::Dead(why)
            })
    }

    /// Wait for one reply line until `deadline`, or forever if there is none.
    /// `Ok(None)` means the deadline passed first; the bot is still alive.
    fn recv_until(&mut self, deadline: Option<Instant>) -> Result<Option<String>, Fault> {
        if let Some(why) = &self.dead {
            return Err(Fault::Dead(why.clone()));
        }
        let got = match deadline {
            Some(d) => self.lines.recv_timeout(d.saturating_duration_since(Instant::now())),
            None => self.lines.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        let why = match got {
            Ok(Line::Text(line)) => return Ok(Some(line)),
            Err(RecvTimeoutError::Timeout) => return Ok(None),
            Ok(Line::Closed(why)) => why,
            Err(RecvTimeoutError::Disconnected) => "reader thread ended".to_string(),
        };
        self.dead = Some(why.clone());
        Err(Fault::Dead(why))
    }

    fn take_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    /// Messages that expect no reply must not be allowed to kill a match just
    /// because the bot has gone away; the next `on_action` will report it.
    fn notify(&mut self, msg: &Value) -> Result<(), Fault> {
        match self.send(msg) {
            Ok(()) | Err(Fault::Dead(_)) => Ok(()),
            Err(e) => Err(e),
        }
    }

    /// Give the process `grace` to exit by itself, then kill it. Never blocks
    /// for longer than that, whatever the bot is doing.
    fn reap(&mut self, grace: Duration) {
        let Some(mut child) = self.child.take() else {
            return;
        };
        let until = Instant::now() + grace;
        loop {
            match child.try_wait() {
                Ok(Some(_)) => return,
                Ok(None) if Instant::now() < until => std::thread::sleep(Duration::from_millis(5)),
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return;
                }
            }
        }
    }

    pub fn is_dead(&self) -> bool {
        self.dead.is_some()
    }
}

impl Seated for SubprocessAgent {
    fn name(&self) -> &str {
        &self.name
    }

    fn entry(&mut self, ctx: &MatchContext) -> Result<(), Fault> {
        let id = self.take_id();
        self.send(&protocol::entry_msg(id, ctx))?;
        let started = Instant::now();
        let deadline = budget(ctx.entry_timeout_ms).map(|d| started + d);
        let Some(line) = self.recv_until(deadline)? else {
            return Err(Fault::Timeout { waited_ms: elapsed_ms(started) });
        };
        match protocol::parse_ready(&line, id) {
            Ok(Some(reported)) => {
                // The bot's own name wins, so reports show what it calls itself.
                self.name = reported;
                Ok(())
            }
            Ok(None) => Ok(()),
            Err(e) => Err(Fault::Protocol(e)),
        }
    }

    fn on_action(&mut self, view: &PlayerView<'_>) -> Turn {
        let id = self.take_id();
        if let Err(fault) = self.send(&protocol::action_request_msg(id, view)) {
            return Turn::on_time(Err(fault));
        }
        let started = Instant::now();
        let limit = budget(view.time_remaining_ms);
        let mut deadline = limit.map(|d| started + d);
        // No bank without a clock: with no deadline there is nothing to extend.
        let mut bank = view
            .time_bank_remaining_ms
            .filter(|_| limit.is_some())
            .and_then(budget);
        let mut used_bank = false;

        loop {
            let line = match self.recv_until(deadline) {
                Ok(Some(line)) => line,
                Ok(None) => {
                    // The deadline passed. The bank engages by itself
                    // (`AGENT_SPEC.md` §3.2): keep waiting, once, for longer.
                    if let (Some(extra), Some(d)) = (bank.take(), deadline) {
                        used_bank = true;
                        deadline = Some(d + extra);
                        continue;
                    }
                    let fault = Fault::Timeout { waited_ms: elapsed_ms(started) };
                    return Turn { reply: Err(fault), used_bank };
                }
                Err(fault) => return Turn { reply: Err(fault), used_bank },
            };
            match protocol::parse_action(&line, id) {
                // The late answer to a request we already gave up on. It is
                // not this request's answer, so drop it and keep waiting on
                // the same deadline.
                Err(ReplyError::IdMismatch { got: Some(old), .. }) if old < id => continue,
                reply => return Turn { reply: reply.map_err(Fault::Protocol), used_bank },
            }
        }
    }

    fn on_hand_start(&mut self, start: &HandStart<'_>) -> Result<(), Fault> {
        let msg = protocol::hand_start_msg(start);
        self.notify(&msg)
    }

    fn on_hand_end(&mut self, result: &HandResult) -> Result<(), Fault> {
        self.notify(&protocol::hand_end_msg(result))
    }

    fn shutdown(&mut self) {
        let _ = self.notify(&protocol::shutdown_msg());
        // Close stdin so a bot blocked reading stdin sees EOF and can exit.
        self.stdin = None;
        // A bot that ignores both still cannot hold the match open.
        self.reap(SHUTDOWN_GRACE);
    }

    fn abandon(&mut self) {
        self.stdin = None;
        self.dead.get_or_insert_with(|| "disqualified".into());
        self.reap(Duration::ZERO);
    }
}

impl Drop for SubprocessAgent {
    fn drop(&mut self) {
        self.stdin = None;
        // Do not leave orphans behind if a match ends abnormally.
        self.reap(Duration::ZERO);
    }
}
