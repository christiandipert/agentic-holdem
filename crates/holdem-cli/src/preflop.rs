//! `holdem preflop-table`: the heads-up equity of every starting hand.
//!
//! There are 169 distinguishable two-card starting hands once you fold suits
//! together — 13 pairs, 78 suited combinations, 78 offsuit — and a great many
//! bots want them ranked. This prints that ranking, measured rather than
//! remembered: for each class it deals an opponent two random cards, runs the
//! board out, and scores both hands with the engine's own evaluator.
//!
//! Why the arena ships it instead of each bot carrying a chart:
//!
//!   * It is checkable. A table pasted from somewhere is an assertion; this one
//!     comes with the program that produced it, and `--samples` lets anyone see
//!     the numbers converge.
//!   * It is language-neutral. A bot in any language can pipe this into a file
//!     at build time, and `js_lag` embeds exactly this ordering.
//!   * It uses the same evaluator the showdown uses, so a bot tuned against it
//!     is tuned against the arena's own idea of which hand wins.
//!
//! What it is *not*: a strategy. Equity against one random hand says nothing
//! about position, stack depth, or what an opponent who just raised is holding.
//! Every house bot that uses the table also corrects for those.

use holdem_agent::Card;
use holdem_core::eval7;

/// xorshift64*, so this needs no RNG dependency and is reproducible from the seed.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    /// Lemire's bounded reduction: one multiply, no modulo bias worth caring about.
    fn below(&mut self, n: usize) -> usize {
        ((self.next() >> 32) as u128 * n as u128 >> 32) as usize
    }
}

const RANKS: [char; 13] = ['2', '3', '4', '5', '6', '7', '8', '9', 'T', 'J', 'Q', 'K', 'A'];

/// Equity of one specific two-card hand against a single random opponent.
fn equity(hole: [Card; 2], samples: u32, rng: &mut Rng) -> f64 {
    let mut deck: Vec<Card> = (0..52)
        .map(Card)
        .filter(|c| *c != hole[0] && *c != hole[1])
        .collect();

    let mut wins = 0.0;
    for _ in 0..samples {
        // Partial Fisher-Yates: seven cards without replacement, without
        // rebuilding the deck every sample.
        for d in 0..7 {
            let pick = d + rng.below(deck.len() - d);
            deck.swap(d, pick);
        }
        let board = [deck[0], deck[1], deck[2], deck[3], deck[4]];
        let mine = eval7(&[hole[0], hole[1], board[0], board[1], board[2], board[3], board[4]]);
        let theirs = eval7(&[deck[5], deck[6], board[0], board[1], board[2], board[3], board[4]]);
        wins += match mine.cmp(&theirs) {
            std::cmp::Ordering::Greater => 1.0,
            std::cmp::Ordering::Equal => 0.5,
            std::cmp::Ordering::Less => 0.0,
        };
    }
    wins / samples as f64
}

pub fn print_table(samples: u32, seed: u64, csv: bool) {
    let mut rng = Rng(if seed == 0 { 0x9E37_79B9_7F4A_7C15 } else { seed });
    let mut rows: Vec<(f64, String)> = Vec::with_capacity(169);

    for hi in (0..13u8).rev() {
        for lo in 0..=hi {
            // Suit numbering is irrelevant to equity; only "same suit or not"
            // matters, so one representative of each class is enough.
            let variants: &[(bool, &str)] = if hi == lo {
                &[(false, "")]
            } else {
                &[(true, "s"), (false, "o")]
            };
            for &(suited, tag) in variants {
                let hole = if hi == lo {
                    [Card::new(hi, 0), Card::new(hi, 1)]
                } else if suited {
                    [Card::new(hi, 0), Card::new(lo, 0)]
                } else {
                    [Card::new(hi, 0), Card::new(lo, 1)]
                };
                let name = format!("{}{}{}", RANKS[hi as usize], RANKS[lo as usize], tag);
                rows.push((equity(hole, samples, &mut rng), name));
            }
        }
    }

    rows.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));

    if csv {
        // Written through a handle so that piping into `head` ends the listing
        // quietly rather than panicking, which is what `println!` does on a
        // closed pipe.
        use std::io::Write;
        let mut out = std::io::stdout().lock();
        let _ = writeln!(out, "rank,hand,equity");
        for (i, (eq, name)) in rows.iter().enumerate() {
            if writeln!(out, "{},{},{:.4}", i + 1, name, eq).is_err() {
                return;
            }
        }
        return;
    }

    println!("Heads-up equity of all 169 starting hands against one random hand.");
    println!("{samples} samples per class, seed {seed}. Strongest first.\n");
    for (i, (eq, name)) in rows.iter().enumerate() {
        print!("{:>3}. {:<4}{:.3}   ", i + 1, name, eq);
        if i % 5 == 4 {
            println!();
        }
    }
    println!("\n\nRe-run with --samples to see how far these have converged, or");
    println!("--csv to pipe the ordering into a bot of your own.");
}
