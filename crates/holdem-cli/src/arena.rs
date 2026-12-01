//! Running one match and summarising it.
//!
//! Shared by the single-match command and the tournament, so both report the
//! same numbers computed the same way.

use holdem_engine::affinity::{self, Pinning};
use holdem_engine::{MatchConfig, Observer, SeatStats, Seated, Table};
use holdem_registry::Launch;
use std::path::Path;

pub struct SeatResult {
    pub name: String,
    pub chips: u64,
    pub net: i64,
    pub stats: SeatStats,
    /// Where it ran: `cpu3`, or why it was not pinned on its own.
    pub placement: String,
}

pub struct MatchSummary {
    pub seats: Vec<SeatResult>,
    pub hands_played: u32,
    /// Every chip in play re-counted at match end. False is an engine bug.
    pub conserved: bool,
    /// Stacks were restored before every hand, so `chips` is not a result and
    /// `net` is.
    pub fixed_stacks: bool,
    /// Why nothing was pinned, when nothing was.
    pub unpinned: Option<String>,
}

impl MatchSummary {
    /// Seat index of the winner: most chips won over the match. Ties go to the
    /// lower seat, which can only happen when a hand limit stops the match.
    ///
    /// Ranked on `net` rather than on the final stack, because under
    /// `fixed_stacks` every final stack is identical by construction.
    pub fn winner(&self) -> usize {
        self.seats
            .iter()
            .enumerate()
            .max_by_key(|(i, s)| (s.net, std::cmp::Reverse(*i)))
            .map(|(i, _)| i)
            .unwrap_or(0)
    }

    /// Big blinds won per 100 hands — the standard poker win-rate unit.
    pub fn bb100(&self, seat: usize, big_blind: u64) -> f64 {
        let hands = self.hands_played.max(1) as f64;
        (self.seats[seat].net as f64 / big_blind as f64) / hands * 100.0
    }
}

/// Spawn the bots, play the match, tear the processes down, return the result.
///
/// `run_dir` receives one `<bot>.stderr` per seat. Anything a bot writes to
/// stderr is captured there and is never a protocol violation.
pub fn run_match(
    cfg: &MatchConfig,
    bots: &[Launch],
    run_dir: &Path,
    observer: Option<Box<dyn Observer>>,
) -> Result<MatchSummary, String> {
    std::fs::create_dir_all(run_dir).map_err(|e| format!("cannot create {}: {e}", run_dir.display()))?;

    // One physical core per bot, planned from this machine's layout
    // (`PLAN.md` Addendum B). Planned per match, so a tournament that is
    // started under `taskset` or on a different lab machine still fits.
    let pinning = affinity::plan(bots.len());

    // `holdem_bots::seat` decides in-process versus subprocess. Everything
    // below this line is identical either way, which is the point of the
    // `Seated` interface.
    let mut agents: Vec<Box<dyn Seated>> = Vec::new();
    let mut placement: Vec<String> = Vec::new();
    for (i, bot) in bots.iter().enumerate() {
        let errpath = run_dir.join(format!("{}.stderr", bot.name));
        let cpu = pinning.cpu(i);
        agents.push(holdem_bots::seat(bot, &errpath, cpu)?);
        placement.push(match cpu {
            _ if holdem_bots::native_name(bot).is_some() => "in-process, on the arena's thread".into(),
            Some(cpu) => format!("cpu{cpu}"),
            None => "unpinned".into(),
        });
    }

    let mut table = Table::new(cfg.clone(), agents);
    if let Some(obs) = observer {
        table = table.with_observer(obs);
    }
    table.run();

    // Two bots can report the same name in `ready`; keep the rows distinct.
    let label = |i: usize| -> String {
        let name = table.name(i);
        if (0..table.n()).filter(|&k| table.name(k) == name).count() > 1 {
            format!("{name}#{i}")
        } else {
            name.to_string()
        }
    };

    let seats: Vec<SeatResult> = (0..table.n())
        .map(|i| SeatResult {
            name: label(i),
            chips: table.stack(i),
            net: table.net(i),
            stats: table.stats[i].clone(),
            placement: placement[i].clone(),
        })
        .collect();

    let total: u64 = seats.iter().map(|s| s.chips).sum();
    Ok(MatchSummary {
        hands_played: table.hands_played,
        conserved: total == cfg.starting_stack * seats.len() as u64,
        fixed_stacks: cfg.fixed_stacks,
        seats,
        unpinned: match pinning {
            Pinning::Unpinned(why) => Some(why),
            Pinning::Pinned(_) => None,
        },
    })
}

/// The per-seat table printed after a single match.
pub fn print_report(summary: &MatchSummary, cfg: &MatchConfig) {
    println!("\n=== match report ===========================================");
    println!(
        "{:<16} {:>9} {:>9} {:>9} {:>7} {:>7} {:>6} {:>5} {:>5} {:>5} {:>5}",
        "agent", "chips", "net", "bb/100", "hands", "actions", "won", "viol", "norm", "tmo", "bank"
    );

    let mut order: Vec<usize> = (0..summary.seats.len()).collect();
    order.sort_by_key(|&i| std::cmp::Reverse(summary.seats[i].net));

    for i in order {
        let s = &summary.seats[i];
        println!(
            "{:<16} {:>9} {:>+9} {:>9.1} {:>7} {:>7} {:>6} {:>5} {:>5} {:>5} {:>5}",
            s.name,
            s.chips,
            s.net,
            summary.bb100(i, cfg.big_blind),
            s.stats.hands_played,
            s.stats.actions,
            s.stats.hands_won,
            s.stats.violations,
            s.stats.normalizations,
            s.stats.timeouts,
            if s.stats.bank_used { "used" } else { "-" },
        );
    }

    let total: u64 = summary.seats.iter().map(|s| s.chips).sum();
    let expected = cfg.starting_stack * summary.seats.len() as u64;
    println!(
        "\nhands played: {}   chip conservation: {} == {}  {}",
        summary.hands_played,
        total,
        expected,
        if summary.conserved { "OK" } else { "FAILED" }
    );
    if summary.fixed_stacks {
        println!(
            "fixed stacks: every hand started from {}, so `chips` is not a result — `net` is.",
            cfg.starting_stack
        );
    }
    match &summary.unpinned {
        Some(why) => println!("cpu: UNPINNED — {why}"),
        None => {
            let seats: Vec<String> =
                summary.seats.iter().map(|s| format!("{} {}", s.name, s.placement)).collect();
            println!("cpu: pinned, one physical core per subprocess bot — {}", seats.join(", "));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn a_match_runs_each_bot_where_the_report_says() {
        // The report is only worth anything if it is true. The fixture bot
        // writes the CPUs the kernel lets it use; compare that with what the
        // report claims for every seat.
        let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../holdem-engine/tests/fixtures/pin_report_bot.py");
        let bot = |name: &str| Launch {
            name: name.into(),
            argv: vec!["python3".into(), fixture.to_str().unwrap().into()],
        };
        let run_dir = std::env::temp_dir().join("holdem-tests").join("arena-pinning");
        let cfg = MatchConfig { max_hands: Some(2), ..MatchConfig::default() };
        let summary = run_match(&cfg, &[bot("a"), bot("b")], &run_dir, None).unwrap();

        if let Some(why) = &summary.unpinned {
            eprintln!("skipping: this machine cannot pin two bots ({why})");
            return;
        }
        for (seat, name) in ["a", "b"].iter().enumerate() {
            let text = std::fs::read_to_string(run_dir.join(format!("{name}.stderr"))).unwrap();
            let seen = text.lines().find_map(|l| l.strip_prefix("self ")).unwrap().trim();
            assert_eq!(
                format!("cpu{seen}"),
                summary.seats[seat].placement,
                "seat {seat} ran somewhere other than its report says"
            );
        }
    }
}
