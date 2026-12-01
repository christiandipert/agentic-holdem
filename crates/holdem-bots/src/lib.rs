//! In-process Rust bots, and the one place that turns a resolved bot into a
//! seated one.
//!
//! `AGENT_SPEC.md` §6.1 offers Rust authors an in-process binding: implement
//! `holdem_agent::Agent` and skip the pipe entirely. This crate is what makes
//! that reachable from the command line and the viewer. A bot registered with
//! a `run` of `["native:<name>"]` is looked up here instead of being executed,
//! and from the engine's point of view the two are indistinguishable —
//! `holdem_engine::Native` adapts an `Agent` to exactly the interface a
//! subprocess bot implements.
//!
//! The one thing an in-process bot genuinely gains is speed: no JSON, no pipe,
//! no process. At a few microseconds per decision that is a rounding error
//! against a 20-second budget, so it matters only to a bot that wants to spend
//! the whole budget searching. The one thing it loses is isolation: a panic
//! takes the arena down with it rather than disqualifying one seat, which is
//! why every bot in this repository that is not demonstrating this binding is
//! a subprocess.

pub mod minimal;

use holdem_engine::{BotSpec, Native, Seated, SubprocessAgent};
use holdem_registry::Launch;
use std::path::Path;

/// The marker that makes a registry entry in-process rather than a command.
pub const NATIVE_PREFIX: &str = "native:";

/// Every in-process bot, by the name that follows `native:`.
pub fn names() -> &'static [&'static str] {
    &["minimal"]
}

/// Build an in-process bot by name, or `None` if there is no such bot.
pub fn native(name: &str) -> Option<Box<dyn Seated>> {
    match name {
        "minimal" => Some(Box::new(Native(minimal::Minimal::default()))),
        _ => None,
    }
}

/// If this launch names an in-process bot, the name after the prefix.
pub fn native_name(launch: &Launch) -> Option<&str> {
    if launch.argv.len() != 1 {
        return None;
    }
    launch.argv[0].strip_prefix(NATIVE_PREFIX)
}

/// Turn a resolved bot into a seated one, in-process or as a child process.
///
/// `stderr_path` and `cpu` are only used for a subprocess: an in-process bot
/// shares the arena's own stderr and the arena's own thread, so it can be
/// neither captured nor pinned on its own. Those are two more differences
/// worth knowing about before choosing the binding.
pub fn seat(launch: &Launch, stderr_path: &Path, cpu: Option<usize>) -> Result<Box<dyn Seated>, String> {
    if let Some(name) = native_name(launch) {
        return native(name).ok_or_else(|| {
            format!(
                "unknown in-process bot {name:?}\navailable: {}",
                names().join(", ")
            )
        });
    }

    let argv: Vec<&str> = launch.argv.iter().map(String::as_str).collect();
    let mut spec = BotSpec::new(&launch.name, &argv);
    spec.cpu = cpu;
    SubprocessAgent::spawn(&spec, stderr_path)
        .map(|a| Box::new(a) as Box<dyn Seated>)
        .map_err(|e| format!("failed to launch {}: {e}", launch.argv.join(" ")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn launch(argv: &[&str]) -> Launch {
        Launch {
            name: "x".into(),
            argv: argv.iter().map(|s| s.to_string()).collect(),
        }
    }

    #[test]
    fn the_marker_distinguishes_in_process_from_a_command() {
        assert_eq!(native_name(&launch(&["native:minimal"])), Some("minimal"));
        assert_eq!(native_name(&launch(&["python3", "bot.py"])), None);
        // A program that merely happens to be called `native:...` with
        // arguments is a command line, not a marker.
        assert_eq!(native_name(&launch(&["native:minimal", "--flag"])), None);
        assert_eq!(native_name(&launch(&["./minimal"])), None);
    }

    #[test]
    fn every_advertised_name_can_be_built() {
        for name in names() {
            assert!(native(name).is_some(), "names() advertises {name:?}");
        }
        assert!(native("nope").is_none());
    }

    #[test]
    fn seating_an_in_process_bot_needs_no_process() {
        // The stderr path is unused for a native bot, so a path that could not
        // be created is proof that nothing was spawned.
        let nowhere = Path::new("/definitely/not/a/directory/x.stderr");
        let seated = match seat(&launch(&["native:minimal"]), nowhere, Some(1)) {
            Ok(s) => s,
            Err(e) => panic!("in-process seating should not touch the disk: {e}"),
        };
        assert_eq!(seated.name(), "rs_minimal");
    }

    #[test]
    fn an_unknown_in_process_name_lists_the_alternatives() {
        let err = match seat(&launch(&["native:nope"]), Path::new("/tmp/x.stderr"), None) {
            Err(e) => e,
            Ok(_) => panic!("an unknown in-process name must not resolve"),
        };
        assert!(err.contains("unknown in-process bot"), "{err}");
        assert!(err.contains("minimal"), "the error should name what exists: {err}");
    }
}
