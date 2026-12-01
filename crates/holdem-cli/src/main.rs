//! Command-line arena: play one match, or run a round robin, and report.

mod arena;
mod conformance;
mod preflop;
mod text;
mod tournament;

use holdem_engine::MatchConfig;
use holdem_registry::{self as registry, Launch};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use text::TextObserver;

const USAGE: &str = "\
agentic-holdem arena

USAGE:
    holdem [OPTIONS]                 Play one match
    holdem tournament [OPTIONS]      Every bot against every other bot
    holdem --list-bots               Show the registered bots
    holdem preflop-table [--csv]     Measured equity of all 169 starting hands
    holdem conformance --bot <bot>   Check one bot against the protocol

OPTIONS:
    --bot <name|argv>  A registered bot by name (see --list-bots), or a command
                       line such as \"python3 my_bot.py\". Repeatable.
                       One match defaults to the two example bots; a tournament
                       defaults to every registered bot.
    --chips <N>        Starting chips per bot (otherwise you will be prompted)
    --sb <N>           Small blind            [default: 50]
    --bb <N>           Big blind              [default: 100]
    --hands <N>        Hand limit             [default: 200]
    --seed <N>         Match seed; same seed replays the same cards [default: random]
    --rounds <N>       Tournament only: matches per pairing [default: 2]
    --fixed-stacks     Reset every stack before each hand, so nobody busts and
                       the match always plays its full --hands limit. Turns the
                       result into a win rate instead of a coin flip.
    --timeout <S>      Seconds per decision before the time bank opens; 0 for
                       no limit. Decimals allowed [default: 20]
    --time-bank <S>    Seconds of one-per-match extension; 0 for none [default: 60]
    --samples <N>      preflop-table only: rollouts per hand class [default: 20000]
    --csv              preflop-table only: machine-readable output
    --quiet            Print only the final report
    --list-bots        List the registered bots and exit
    --names            With --list-bots: print only names, one per line
    -h, --help         Show this message
";

struct Args {
    tournament: bool,
    preflop_table: bool,
    conformance: bool,
    list_bots: bool,
    names: bool,
    samples: u32,
    csv: bool,
    chips: Option<u64>,
    sb: u64,
    bb: u64,
    hands: u32,
    seed: Option<u64>,
    rounds: u32,
    bots: Vec<String>,
    quiet: bool,
    fixed_stacks: bool,
    timeout_ms: u64,
    time_bank_ms: u64,
}

/// Seconds, possibly fractional, as whole milliseconds.
fn parse_seconds(flag: &str, value: &str) -> Result<u64, String> {
    let secs: f64 = value.parse().map_err(|e| format!("{flag}: {e}"))?;
    if !secs.is_finite() || secs < 0.0 {
        return Err(format!("{flag}: expected a number of seconds, got {value:?}"));
    }
    Ok((secs * 1000.0).round() as u64)
}

fn parse_args() -> Result<Args, String> {
    let mut a = Args {
        tournament: false,
        preflop_table: false,
        conformance: false,
        list_bots: false,
        names: false,
        samples: 20_000,
        csv: false,
        chips: None,
        sb: 50,
        bb: 100,
        hands: 200,
        seed: None,
        rounds: 2,
        bots: Vec::new(),
        quiet: false,
        fixed_stacks: false,
        timeout_ms: 20_000,
        time_bank_ms: 60_000,
    };
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let mut i = 0;
    while i < argv.len() {
        let next = |i: usize| -> Result<String, String> {
            argv.get(i + 1)
                .cloned()
                .ok_or_else(|| format!("{} needs a value", argv[i]))
        };
        match argv[i].as_str() {
            "-h" | "--help" => {
                print!("{USAGE}");
                std::process::exit(0);
            }
            // Accepted anywhere rather than only first, because `holdem --seed 1
            // tournament` is the order people actually type after a match.
            "tournament" => a.tournament = true,
            "preflop-table" => a.preflop_table = true,
            "conformance" => a.conformance = true,
            "--list-bots" => a.list_bots = true,
            "--names" => a.names = true,
            "--csv" => a.csv = true,
            "--samples" => {
                a.samples = next(i)?.parse().map_err(|e| format!("--samples: {e}"))?;
                i += 1;
            }
            "--quiet" => a.quiet = true,
            "--fixed-stacks" => a.fixed_stacks = true,
            "--chips" => {
                a.chips = Some(next(i)?.parse().map_err(|e| format!("--chips: {e}"))?);
                i += 1;
            }
            "--sb" => {
                a.sb = next(i)?.parse().map_err(|e| format!("--sb: {e}"))?;
                i += 1;
            }
            "--bb" => {
                a.bb = next(i)?.parse().map_err(|e| format!("--bb: {e}"))?;
                i += 1;
            }
            "--hands" => {
                a.hands = next(i)?.parse().map_err(|e| format!("--hands: {e}"))?;
                i += 1;
            }
            "--seed" => {
                a.seed = Some(next(i)?.parse().map_err(|e| format!("--seed: {e}"))?);
                i += 1;
            }
            "--rounds" => {
                a.rounds = next(i)?.parse().map_err(|e| format!("--rounds: {e}"))?;
                i += 1;
            }
            "--bot" => {
                a.bots.push(next(i)?);
                i += 1;
            }
            "--timeout" => {
                a.timeout_ms = parse_seconds("--timeout", &next(i)?)?;
                i += 1;
            }
            "--time-bank" => {
                a.time_bank_ms = parse_seconds("--time-bank", &next(i)?)?;
                i += 1;
            }
            other => return Err(format!("unknown argument {other:?}\n\n{USAGE}")),
        }
        i += 1;
    }
    if a.rounds == 0 {
        return Err("--rounds must be at least 1".into());
    }
    if a.samples == 0 {
        return Err("--samples must be at least 1".into());
    }
    Ok(a)
}

fn prompt_chips() -> u64 {
    loop {
        print!("Starting chips per bot [10000]: ");
        io::stdout().flush().ok();
        let mut line = String::new();
        if io::stdin().read_line(&mut line).is_err() {
            return 10_000;
        }
        let t = line.trim();
        if t.is_empty() {
            return 10_000;
        }
        match t.parse::<u64>() {
            Ok(n) if n > 0 => return n,
            _ => println!("  please enter a positive whole number of chips"),
        }
    }
}

/// Seed from the clock when the user did not pin one, and always print it so
/// any match can be replayed exactly.
fn random_seed() -> u64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0x5EED)
}

fn die(message: String) -> ! {
    eprintln!("error: {message}");
    std::process::exit(1);
}

/// Resolve `--bot` values, or fall back to the default line-up for the command.
fn seat_bots(root: &Path, args: &Args) -> Vec<Launch> {
    if !args.bots.is_empty() {
        let bots: Vec<Launch> = args
            .bots
            .iter()
            .enumerate()
            .map(|(i, value)| registry::resolve(root, value, i).unwrap_or_else(|e| die(e)))
            .collect();
        // A registered bot already had its prerequisites checked by the
        // registry. A hand-written command line did not, and a missing
        // executable is worth a clearer error than the OS gives.
        for bot in &bots {
            check_launchable(root, bot);
        }
        return bots;
    }

    let registered = registry::load_all(root);
    if registered.is_empty() {
        die(format!(
            "no bots found under {}\n\
             hint: bots are found relative to the current directory, so run this from the\n\
             \x20     repository root (you are in {})",
            root.join("bots").display(),
            root.display()
        ));
    }

    if args.tournament {
        // Every bot that is actually runnable. Skipping an unbuilt one beats
        // refusing to start a 50-match tournament over it.
        let (ready, missing): (Vec<_>, Vec<_>) =
            registered.into_iter().partition(|b| b.missing(root).is_none());
        for b in &missing {
            let hint = b.build.clone().unwrap_or_else(|| "make bots".into());
            eprintln!("warning: skipping {} (not built; {hint})", b.name);
        }
        if ready.len() < 2 {
            die("fewer than two bots are built\nhint: run  make bots".into());
        }
        return ready
            .iter()
            .map(|b| Launch { name: b.name.clone(), argv: b.argv(root) })
            .collect();
    }

    // One match: the two example bots, which is what the README promises.
    let defaults = ["cpp_halfpot", "py_caller"];
    defaults
        .iter()
        .map(|name| registry::resolve(root, name, 0).unwrap_or_else(|e| die(e)))
        .collect()
}

/// Fail early, and usefully, on a command line that cannot start.
fn check_launchable(root: &Path, bot: &Launch) {
    // An in-process bot is a name, not a program; `holdem_bots::seat` validates
    // it and lists the alternatives if it is wrong.
    if holdem_bots::native_name(bot).is_some() {
        return;
    }
    let program = &bot.argv[0];
    let on_path = !program.contains('/');
    if on_path || Path::new(program).exists() {
        return;
    }
    let mut message = format!("bot executable not found: {program}");
    if !root.join("bots").is_dir() {
        message.push_str(&format!(
            "\nhint: bots are found relative to the current directory, so run this from the\n\
             \x20     repository root (you are in {})",
            root.display()
        ));
    } else {
        message.push_str("\nhint: if it needs compiling first, run  make bots");
    }
    die(message);
}

fn main() {
    let args = match parse_args() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("error: {e}");
            std::process::exit(2);
        }
    };

    let root = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));

    if args.list_bots {
        if args.names {
            registry::print_names(&root);
        } else {
            registry::print_list(&root);
        }
        return;
    }

    if args.conformance {
        if args.bots.is_empty() {
            die("conformance needs a bot\nusage: holdem conformance --bot <name|argv>".into());
        }
        let specs = seat_bots(&root, &args);
        let dir = root.join("runs").join("conformance");
        let mut all_passed = true;
        for (i, spec) in specs.iter().enumerate() {
            if i > 0 {
                println!();
            }
            let label = spec.name.split('#').next().unwrap_or(&spec.name).to_string();
            if holdem_bots::native_name(spec).is_some() {
                // An in-process bot never touches the wire, so there is no
                // protocol to check: the compiler already guaranteed it.
                println!("=== conformance: {label} ===");
                println!("in-process Rust bot: the Agent trait is checked by the compiler,");
                println!("so there is no wire protocol here to get wrong. Nothing to test.\n");
                continue;
            }
            match conformance::run(&spec.argv, &label, &dir) {
                Ok(passed) => all_passed &= passed,
                Err(e) => die(e),
            }
        }
        // A non-zero exit is what makes this usable in a build or a CI step.
        std::process::exit(if all_passed { 0 } else { 1 });
    }

    if args.preflop_table {
        // Seeded so the table is reproducible; --seed changes which sample set
        // you get, not which hands are better.
        preflop::print_table(args.samples, args.seed.unwrap_or(0x5EED), args.csv);
        return;
    }

    let specs = seat_bots(&root, &args);
    // A tournament of 50 matches should not stop to ask a question, so it takes
    // the default stack rather than prompting.
    let chips = match (args.chips, args.tournament) {
        (Some(n), _) => n,
        (None, true) => 10_000,
        (None, false) => prompt_chips(),
    };
    let seed = args.seed.unwrap_or_else(random_seed);

    let cfg = MatchConfig {
        starting_stack: chips,
        small_blind: args.sb,
        big_blind: args.bb,
        ante: 0,
        max_hands: Some(args.hands),
        seed,
        action_timeout_ms: args.timeout_ms,
        time_bank_ms: (args.time_bank_ms > 0).then_some(args.time_bank_ms),
        fixed_stacks: args.fixed_stacks,
        ..MatchConfig::default()
    };

    if args.tournament {
        let settings = tournament::Settings {
            rounds: args.rounds,
            quiet: args.quiet,
        };
        if let Err(e) = tournament::run(&root, &specs, &cfg, &settings) {
            die(e);
        }
        return;
    }

    println!("=== agentic-holdem ===");
    println!(
        "seats {}   chips {}   blinds {}/{}   hands {}   seed {}",
        specs.len(),
        chips,
        cfg.small_blind,
        cfg.big_blind,
        args.hands,
        seed
    );
    println!("(replay this match exactly with --seed {seed})");

    let run_dir = root.join("runs").join(format!("seed-{seed}"));
    let observer = Box::new(TextObserver::new(!args.quiet));
    let summary = match arena::run_match(&cfg, &specs, &run_dir, Some(observer)) {
        Ok(s) => s,
        Err(e) => die(e),
    };

    arena::print_report(&summary, &cfg);
    println!("\nbot stderr captured in {}", run_dir.display());
}
