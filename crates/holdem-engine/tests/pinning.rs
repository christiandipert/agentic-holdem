//! CPU pinning, checked from the bot's side.
//!
//! A fixture bot reports the CPUs the kernel lets it — and a process it
//! starts — run on. The test compares that with the plan, and checks the
//! planned CPUs against the machine's own `/sys` topology, read here
//! directly rather than through the code under test.

use holdem_engine::affinity::{self, Pinning};
use holdem_engine::{BotSpec, MatchConfig, Seated, SubprocessAgent, Table};
use std::path::PathBuf;

fn fixture(name: &str) -> String {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
        .to_str()
        .unwrap()
        .to_string()
}

fn stderr_path(test: &str, seat: usize) -> PathBuf {
    let dir = std::env::temp_dir().join("holdem-tests").join(test);
    std::fs::create_dir_all(&dir).unwrap();
    dir.join(format!("seat{seat}.stderr"))
}

/// Play a short match of `pin_report_bot.py`s, seat `i` pinned to `cpus[i]`,
/// and return what each bot said about itself and its child.
fn report(test: &str, cpus: &[Option<usize>]) -> Vec<(String, String)> {
    let agents: Vec<Box<dyn Seated>> = cpus
        .iter()
        .enumerate()
        .map(|(i, &cpu)| {
            let mut spec = BotSpec::new(
                &format!("seat{i}"),
                &["python3", &fixture("pin_report_bot.py")],
            );
            spec.cpu = cpu;
            Box::new(SubprocessAgent::spawn(&spec, &stderr_path(test, i)).expect("spawn"))
                as Box<dyn Seated>
        })
        .collect();
    let cfg = MatchConfig {
        max_hands: Some(3),
        ..MatchConfig::default()
    };
    let mut t = Table::new(cfg, agents);
    t.run();
    assert_eq!(t.hands_played, 3);

    (0..cpus.len())
        .map(|i| {
            let text = std::fs::read_to_string(stderr_path(test, i)).unwrap();
            let field = |tag: &str| {
                text.lines()
                    .find_map(|l| l.strip_prefix(tag))
                    .unwrap_or_else(|| panic!("seat {i} did not report {tag:?}: {text:?}"))
                    .trim()
                    .to_string()
            };
            (field("self "), field("child "))
        })
        .collect()
}

/// The kernel's own list of hardware threads sharing a core with `cpu`.
fn siblings(cpu: usize) -> String {
    let path = format!("/sys/devices/system/cpu/cpu{cpu}/topology/thread_siblings_list");
    std::fs::read_to_string(path).unwrap().trim().to_string()
}

/// `Cpus_allowed_list` for this test process, from the kernel.
fn my_cpus() -> String {
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    let list = status
        .lines()
        .find_map(|l| l.strip_prefix("Cpus_allowed_list:"))
        .unwrap()
        .trim();
    affinity::parse_cpu_list(list)
        .unwrap()
        .iter()
        .map(usize::to_string)
        .collect::<Vec<_>>()
        .join(",")
}

#[test]
fn each_bot_and_everything_it_starts_runs_on_its_own_core() {
    let cpus = match affinity::plan(3) {
        Pinning::Pinned(cpus) => cpus,
        Pinning::Unpinned(why) => {
            eprintln!("skipping: this machine cannot pin three bots ({why})");
            return;
        }
    };
    let planned: Vec<Option<usize>> = cpus.iter().copied().map(Some).collect();
    let seen = report("pinned", &planned);

    for (seat, (me, child)) in seen.iter().enumerate() {
        let cpu = cpus[seat].to_string();
        assert_eq!(*me, cpu, "seat {seat} should be allowed exactly cpu{cpu}");
        assert_eq!(*child, cpu, "a process seat {seat} starts inherits its pin");
    }
    // Different CPUs are not enough: two hardware threads of one core would
    // still share its execution units and cache.
    let cores: Vec<String> = cpus.iter().map(|&c| siblings(c)).collect();
    for a in 0..cores.len() {
        for b in a + 1..cores.len() {
            assert_ne!(
                cores[a], cores[b],
                "seats {a} and {b} share a core: {cpus:?}"
            );
        }
    }
}

#[test]
fn an_unpinned_bot_may_run_anywhere_the_arena_may() {
    let seen = report("unpinned", &[None, None]);
    for (me, child) in &seen {
        assert_eq!(*me, my_cpus());
        assert_eq!(*child, my_cpus());
    }
}

#[test]
fn a_cpu_that_cannot_be_used_fails_the_launch_instead_of_running_unpinned() {
    // Running unpinned while the report says "pinned" would be the worst
    // outcome, so a pin that fails must stop the bot from starting at all.
    let mut spec = BotSpec::new("nowhere", &["python3", &fixture("pin_report_bot.py")]);
    spec.cpu = Some(100_000);
    let err = match SubprocessAgent::spawn(&spec, &stderr_path("badcpu", 0)) {
        Err(e) => e,
        Ok(_) => panic!("a bot pinned to cpu100000 must not start"),
    };
    assert!(err.to_string().contains("cpu100000"), "{err}");
}
