//! Round-robin: every bot against every other bot, both seats.
//!
//! One match tells you almost nothing. A heads-up match of a couple of hundred
//! hands is decided by a handful of big pots, and whoever wakes up with the
//! better hand in them wins regardless of who plays better. The round robin is
//! the answer to that: many matches, every pairing, and each pairing played
//! from both seats so that positional luck cancels instead of accumulating.
//!
//! Everything derives from one seed. Pair *i*, round *r* plays at
//! `seed + i * 1009 + r`, so a whole tournament replays exactly from its
//! printed seed and any single match inside it can be reproduced on its own
//! with `--seed`.
//!
//! Matches run one at a time. Running them in parallel would be faster and
//! would also invalidate the result: `AGENT_SPEC.md` §2.1 promises every bot a
//! performance core to itself, and the moment two matches share the machine a
//! search bot's budget starts depending on what else is running.

use crate::arena::{self, MatchSummary};
use holdem_engine::MatchConfig;
use holdem_registry::Launch;
use std::collections::HashMap;
use std::path::Path;
use std::time::Instant;

pub struct Settings {
    pub rounds: u32,
    pub quiet: bool,
}

struct Totals {
    matches: u32,
    wins: u32,
    hands: u64,
    net: i64,
    actions: u64,
    violations: u32,
    normalizations: u32,
    timeouts: u32,
}

impl Default for Totals {
    fn default() -> Self {
        Totals {
            matches: 0,
            wins: 0,
            hands: 0,
            net: 0,
            actions: 0,
            violations: 0,
            normalizations: 0,
            timeouts: 0,
        }
    }
}

pub fn run(
    root: &Path,
    specs: &[Launch],
    base: &MatchConfig,
    settings: &Settings,
) -> Result<(), String> {
    if specs.len() < 2 {
        return Err("a tournament needs at least two bots".into());
    }

    let pairs: Vec<(usize, usize)> = (0..specs.len())
        .flat_map(|a| (a + 1..specs.len()).map(move |b| (a, b)))
        .collect();
    let total_matches = pairs.len() as u32 * settings.rounds;

    println!("=== agentic-holdem round robin ===");
    println!(
        "{} bots   {} pairings   {} rounds each   {} matches",
        specs.len(),
        pairs.len(),
        settings.rounds,
        total_matches
    );
    println!(
        "chips {}   blinds {}/{}   hand cap {}   seed {}",
        base.starting_stack,
        base.small_blind,
        base.big_blind,
        base.max_hands.unwrap_or(0),
        base.seed
    );
    println!("cpu: {}", holdem_engine::affinity::plan(2).describe());
    println!("(replay this tournament exactly with --seed {})\n", base.seed);

    let mut totals: HashMap<String, Totals> = HashMap::new();
    // head_to_head[(a, b)] is a's net chips against b, summed over rounds.
    let mut head_to_head: HashMap<(String, String), i64> = HashMap::new();
    let tourney_dir = root.join("runs").join(format!("tourney-{}", base.seed));
    let mut played = 0u32;
    let mut unconserved = 0u32;
    // A fixed-stack tournament runs every match to the hand cap instead of
    // stopping at a bust, which can take many minutes. Reporting progress
    // against the clock is the difference between waiting and wondering.
    let started = Instant::now();

    for (pair_index, &(a, b)) in pairs.iter().enumerate() {
        for round in 0..settings.rounds {
            // Swap seats every other round: heads-up the button posts the small
            // blind and acts first preflop, which is worth real money, so a
            // pairing played from one seat only measures the seat as much as
            // the bot.
            let (left, right) = if round % 2 == 0 { (a, b) } else { (b, a) };
            let seated = [specs[left].clone(), specs[right].clone()];

            let cfg = MatchConfig {
                seed: base.seed.wrapping_add(pair_index as u64 * 1009 + round as u64),
                ..base.clone()
            };
            let run_dir = tourney_dir.join(format!(
                "{}-vs-{}-r{round}",
                seated[0].name, seated[1].name
            ));

            let summary = arena::run_match(&cfg, &seated, &run_dir, None)?;
            played += 1;
            if !summary.conserved {
                unconserved += 1;
            }

            record(&mut totals, &mut head_to_head, &seated, &summary);

            if !settings.quiet {
                let w = summary.winner();
                println!(
                    "[{played:>3}/{total_matches}] {:<13} vs {:<13}  {:<13} wins {:>+7}  {:>4} hands  {:>10}",
                    seated[0].name,
                    seated[1].name,
                    summary.seats[w].name,
                    summary.seats[w].net,
                    summary.hands_played,
                    eta(started, played, total_matches),
                );
            }
        }
    }

    leaderboard(&totals, base.big_blind, base.fixed_stacks);
    cross_table(specs, &head_to_head, base.big_blind, settings.rounds);

    println!(
        "\n{played} matches played in {}   chip conservation: {}",
        duration(started.elapsed()),
        if unconserved == 0 {
            "OK in every match".to_string()
        } else {
            format!("FAILED in {unconserved} match(es)")
        }
    );
    println!("bot stderr captured under {}", tourney_dir.display());
    Ok(())
}

fn record(
    totals: &mut HashMap<String, Totals>,
    head_to_head: &mut HashMap<(String, String), i64>,
    seated: &[Launch; 2],
    summary: &MatchSummary,
) {
    let winner = summary.winner();
    for (i, seat) in summary.seats.iter().enumerate() {
        // Index by the spec name rather than the name the bot reported, so a
        // bot that renames itself in `ready` still aggregates correctly.
        let name = seated[i].name.clone();
        let opponent = seated[1 - i].name.clone();
        let t = totals.entry(name.clone()).or_default();
        t.matches += 1;
        t.wins += u32::from(i == winner);
        t.hands += seat.stats.hands_played as u64;
        t.net += seat.net;
        t.actions += seat.stats.actions as u64;
        t.violations += seat.stats.violations;
        t.normalizations += seat.stats.normalizations;
        t.timeouts += seat.stats.timeouts;
        *head_to_head.entry((name, opponent)).or_insert(0) += seat.net;
    }
}

fn leaderboard(totals: &HashMap<String, Totals>, big_blind: u64, fixed_stacks: bool) {
    let mut rows: Vec<(&String, &Totals)> = totals.iter().collect();
    // Ranked on net chips, not on bb/100. A match here usually ends with
    // somebody busted, so the hand count is itself a result: busting an
    // opponent on hand 1 is a 100 bb win over one hand, which is a bb/100 in
    // the thousands and swamps everything else in the table. Net chips are
    // bounded by the stacks and stay comparable.
    rows.sort_by_key(|(_, t)| std::cmp::Reverse(t.net));
    let rate = |t: &Totals| (t.net as f64 / big_blind as f64) / t.hands.max(1) as f64 * 100.0;

    println!("\n=== leaderboard =====================================================");
    println!(
        "{:<14} {:>9} {:>7} {:>10} {:>9} {:>7} {:>5} {:>5} {:>5}",
        "bot", "net", "matches", "won", "bb/100", "hands", "viol", "norm", "tmo"
    );
    for (name, t) in rows {
        println!(
            "{:<14} {:>+9} {:>7} {:>10} {:>9.1} {:>7} {:>5} {:>5} {:>5}",
            name,
            t.net,
            t.matches,
            format!("{} ({:.0}%)", t.wins, 100.0 * t.wins as f64 / t.matches.max(1) as f64),
            rate(t),
            t.hands,
            t.violations,
            t.normalizations,
            t.timeouts,
        );
    }
    println!("\nnet is chips won or lost across every match, and is what the table is ranked on.");
    if fixed_stacks {
        println!("Stacks were reset before every hand, so every bot played the same number of");
        println!("hands and bb/100 is a real win rate. This is the column to compare.");
    } else {
        println!("bb/100 is big blinds per 100 hands; it is noisy here, because a match that ends");
        println!("in a bust packs a whole stack into very few hands. Compare bots with");
        println!("--fixed-stacks, which plays every match to the hand limit.");
    }
    println!("viol and norm should be 0 for every bot. Anything else is a protocol bug.");
}

fn cross_table(
    specs: &[Launch],
    head_to_head: &HashMap<(String, String), i64>,
    big_blind: u64,
    rounds: u32,
) {
    println!("\n=== head to head, net big blinds =====================================");
    print!("{:<14}", "");
    for s in specs {
        print!("{:>9}", short(&s.name));
    }
    println!();

    for row in specs {
        print!("{:<14}", row.name);
        for col in specs {
            if row.name == col.name {
                print!("{:>9}", "-");
                continue;
            }
            match head_to_head.get(&(row.name.clone(), col.name.clone())) {
                // Each pairing played the same number of hands for both sides,
                // so dividing the net by the big blind is enough to compare
                // cells; the per-bot hand counts live in the leaderboard.
                Some(&net) => print!("{:>+9}", net / big_blind.max(1) as i64),
                None => print!("{:>9}", "."),
            }
        }
        println!();
    }
    println!(
        "\nEach cell is the row bot's net against the column bot in big blinds, over {rounds} \
         match(es)\nper pairing with the seats swapped. Positive means the row bot won."
    );
}

/// `3m12s left` once there is enough history to project from, else elapsed.
fn eta(started: Instant, done: u32, total: u32) -> String {
    let elapsed = started.elapsed();
    if done == 0 || done >= total {
        return duration(elapsed);
    }
    let per = elapsed.as_secs_f64() / done as f64;
    let left = std::time::Duration::from_secs_f64(per * (total - done) as f64);
    format!("{} left", duration(left))
}

fn duration(d: std::time::Duration) -> String {
    let secs = d.as_secs();
    if secs >= 60 {
        format!("{}m{:02}s", secs / 60, secs % 60)
    } else {
        format!("{secs}s")
    }
}

/// Column headers for the cross table, which has to fit a terminal.
fn short(name: &str) -> String {
    if name.len() <= 8 {
        name.to_string()
    } else {
        name.chars().take(8).collect()
    }
}
