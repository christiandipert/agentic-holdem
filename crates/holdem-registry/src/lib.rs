//! The bot registry: `--bot java_nit` instead of `--bot "java -cp bots/java_nit Nit"`.
//!
//! A registered bot is a directory under `bots/` containing a `bot.json`
//! manifest. The engine does not read manifests — it only ever takes an argv —
//! so the registry is purely a convenience for the things people type at, and
//! nothing a bot can put in a manifest gives it any power over a match.
//!
//! It lives in its own crate because both front ends need it and they must
//! agree: a bot named on the command line and the same bot named in the viewer
//! have to resolve to the same process. This crate deliberately does not
//! depend on the engine — it deals in argv, not in anything that can play
//! poker.
//!
//! ```json
//! {
//!   "name": "java_nit",
//!   "language": "Java",
//!   "strategy": "Rock: a fixed premium range, value bets only, never bluffs",
//!   "run": ["java", "-cp", "bots/java_nit", "Nit"],
//!   "build": "make -C bots/java_nit",
//!   "requires": ["bots/java_nit/Nit.class"]
//! }
//! ```
//!
//! `name`, `language`, `strategy` and `run` are required. `build` and
//! `requires` are optional and exist only so a bot that has not been compiled
//! yet produces the command to fix it rather than a bare "not found": `run`
//! for a JVM bot starts with `java`, which always exists, so the manifest has
//! to say what else is needed.
//!
//! Paths in `run` and `requires` are relative to the repository root. They are
//! resolved against it when a bot is launched, so a front end that knows where
//! the repository is — the viewer finds it at compile time — can be started
//! from any directory.

use serde_json::Value;
use std::io::Write;
use std::path::Path;
#[cfg(test)]
use std::path::PathBuf;

pub struct BotEntry {
    pub name: String,
    pub language: String,
    pub strategy: String,
    pub run: Vec<String>,
    /// Shell command that builds this bot, shown when `requires` is missing.
    pub build: Option<String>,
    /// Files that must exist before the bot can run.
    pub requires: Vec<String>,
}

impl BotEntry {
    /// The command line to launch this bot, with its relative paths resolved
    /// against `root`.
    ///
    /// An element is treated as a path exactly when it contains a separator,
    /// which is what distinguishes `bots/java_nit` (a classpath to resolve)
    /// from `java` and `Nit` (a program to find on `PATH` and a class name).
    pub fn argv(&self, root: &Path) -> Vec<String> {
        self.run
            .iter()
            .map(|part| {
                let p = Path::new(part);
                if part.contains('/') && p.is_relative() {
                    root.join(p).to_string_lossy().into_owned()
                } else {
                    part.clone()
                }
            })
            .collect()
    }

    /// The first declared prerequisite that is missing, if any.
    pub fn missing(&self, root: &Path) -> Option<String> {
        self.requires
            .iter()
            .find(|p| !root.join(p).exists())
            .cloned()
    }
}

fn parse(path: &Path) -> Result<BotEntry, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let v: Value =
        serde_json::from_str(&text).map_err(|e| format!("{}: invalid JSON: {e}", path.display()))?;

    let string = |key: &str| -> Result<String, String> {
        v.get(key)
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| format!("{}: missing string field {key:?}", path.display()))
    };
    let strings = |key: &str| -> Vec<String> {
        v.get(key)
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default()
    };

    let run = strings("run");
    if run.is_empty() {
        return Err(format!("{}: \"run\" must be a non-empty array", path.display()));
    }

    Ok(BotEntry {
        name: string("name")?,
        language: string("language")?,
        strategy: string("strategy")?,
        run,
        build: v.get("build").and_then(Value::as_str).map(str::to_string),
        requires: strings("requires"),
    })
}

/// Every bot under `bots/`, by name. A malformed manifest is reported and
/// skipped rather than fatal: one broken bot should not stop the arena.
pub fn load_all(root: &Path) -> Vec<BotEntry> {
    let dir = root.join("bots");
    let mut out = Vec::new();
    let entries = match std::fs::read_dir(&dir) {
        Ok(e) => e,
        Err(_) => return out,
    };
    for entry in entries.flatten() {
        let manifest = entry.path().join("bot.json");
        if !manifest.is_file() {
            continue;
        }
        match parse(&manifest) {
            Ok(bot) => out.push(bot),
            Err(e) => eprintln!("warning: ignoring bot: {e}"),
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

pub fn find(root: &Path, name: &str) -> Option<BotEntry> {
    load_all(root).into_iter().find(|b| b.name == name)
}

/// A resolved bot: the name to show in reports, and the command to run.
#[derive(Clone, Debug)]
pub struct Launch {
    pub name: String,
    pub argv: Vec<String>,
}

/// Turn one `--bot` value into something launchable.
///
/// A bare word is looked up in the registry; anything with a space or a path
/// separator is taken as a command line, so `--bot "python3 my_bot.py"` keeps
/// working for a bot that is not registered. `index` only disambiguates the
/// label when the same command is seated twice.
pub fn resolve(root: &Path, value: &str, index: usize) -> Result<Launch, String> {
    let looks_like_a_name = !value.contains(char::is_whitespace) && !value.contains('/');

    if looks_like_a_name {
        if let Some(bot) = find(root, value) {
            if let Some(missing) = bot.missing(root) {
                let hint = bot.build.clone().unwrap_or_else(|| "make bots".into());
                return Err(format!(
                    "bot {value:?} has not been built yet: {missing} is missing\nhint: {hint}"
                ));
            }
            return Ok(Launch { name: bot.name.clone(), argv: bot.argv(root) });
        }
        let known: Vec<String> = load_all(root).into_iter().map(|b| b.name).collect();
        return Err(format!(
            "unknown bot {value:?}\nregistered bots: {}\nhint: pass a command line instead, e.g. --bot \"python3 my_bot.py\"",
            known.join(", ")
        ));
    }

    let parts: Vec<String> = value.split_whitespace().map(str::to_string).collect();
    let name = parts
        .last()
        .and_then(|p| p.rsplit('/').next())
        .unwrap_or("bot");
    Ok(Launch { name: format!("{name}#{index}"), argv: parts })
}

/// Just the names, one per line, for a shell loop. `--list-bots --names`.
///
/// Written through a handle rather than `println!` so that a closed pipe —
/// `--list-bots --names | head` — ends the listing quietly instead of
/// panicking, which is what `println!` does on a write error.
pub fn print_names(root: &Path) {
    let mut out = std::io::stdout().lock();
    for b in load_all(root) {
        if b.missing(root).is_none() && writeln!(out, "{}", b.name).is_err() {
            return;
        }
    }
}

/// Printed by `--list-bots`. Tolerates a closed pipe, as `print_names` does.
pub fn print_list(root: &Path) {
    let mut out = std::io::stdout().lock();
    let bots = load_all(root);
    if bots.is_empty() {
        let _ = writeln!(out, "no bots found under {}", root.join("bots").display());
        let _ = writeln!(out, "(are you running this from the repository root?)");
        return;
    }
    let width = bots.iter().map(|b| b.name.len()).max().unwrap_or(4);
    let _ = writeln!(out, "{:<width$}  {:<11}  strategy", "bot", "language");
    for b in &bots {
        let built = match b.missing(root) {
            Some(_) => "  [not built]",
            None => "",
        };
        if writeln!(out, "{:<width$}  {:<11}  {}{built}", b.name, b.language, b.strategy).is_err() {
            return;
        }
    }
    let _ = writeln!(out, "\nseat one with:  --bot <name>");
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A throwaway `bots/` tree, so these tests do not depend on which bots
    /// happen to be checked in.
    struct Fixture(PathBuf);

    impl Fixture {
        fn new(name: &str) -> Fixture {
            let root = std::env::temp_dir().join(format!("holdem-registry-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir_all(root.join("bots")).unwrap();
            Fixture(root)
        }
        fn bot(&self, dir: &str, manifest: &str) -> &Fixture {
            let d = self.0.join("bots").join(dir);
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join("bot.json"), manifest).unwrap();
            self
        }
        fn touch(&self, path: &str) -> &Fixture {
            let p = self.0.join(path);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, "").unwrap();
            self
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    const PY: &str = r#"{"name":"demo","language":"Python 3","strategy":"folds",
                         "run":["python3","bots/demo/bot.py"]}"#;

    #[test]
    fn a_bare_name_resolves_through_the_registry() {
        let f = Fixture::new("name");
        f.bot("demo", PY);
        let got = resolve(&f.0, "demo", 0).unwrap();
        assert_eq!(got.name, "demo");
        // The interpreter stays a bare name for PATH lookup; the script is
        // rooted, so the bot can be launched from any directory.
        assert_eq!(got.argv[0], "python3");
        assert_eq!(
            got.argv[1],
            f.0.join("bots/demo/bot.py").to_string_lossy()
        );
    }

    #[test]
    fn a_command_line_is_taken_literally() {
        let f = Fixture::new("argv");
        f.bot("demo", PY);
        // Unregistered, and must keep working: this is the escape hatch for a
        // bot someone is still writing.
        let got = resolve(&f.0, "python3 /tmp/mine.py", 3).unwrap();
        assert_eq!(got.argv, ["python3", "/tmp/mine.py"]);
        assert_eq!(got.name, "mine.py#3", "the index keeps duplicate seats apart");
    }

    #[test]
    fn an_unknown_name_lists_what_is_available() {
        let f = Fixture::new("unknown");
        f.bot("demo", PY);
        let err = resolve(&f.0, "nope", 0).unwrap_err();
        assert!(err.contains("unknown bot"), "{err}");
        assert!(err.contains("demo"), "the error should name the alternatives: {err}");
    }

    #[test]
    fn an_unbuilt_bot_reports_how_to_build_it() {
        let f = Fixture::new("unbuilt");
        f.bot(
            "comp",
            r#"{"name":"comp","language":"C++17","strategy":"x","run":["bots/comp/comp"],
                "build":"make -C bots/comp","requires":["bots/comp/comp"]}"#,
        );
        let err = resolve(&f.0, "comp", 0).unwrap_err();
        assert!(err.contains("has not been built"), "{err}");
        assert!(err.contains("make -C bots/comp"), "the hint should be the fix: {err}");

        // Once the artefact exists it resolves normally.
        f.touch("bots/comp/comp");
        assert_eq!(
            resolve(&f.0, "comp", 0).unwrap().argv,
            [f.0.join("bots/comp/comp").to_string_lossy().into_owned()]
        );
    }

    #[test]
    fn a_broken_manifest_is_skipped_not_fatal() {
        let f = Fixture::new("broken");
        f.bot("demo", PY);
        f.bot("trash", "{ this is not json");
        f.bot("empty_run", r#"{"name":"e","language":"l","strategy":"s","run":[]}"#);
        let names: Vec<String> = load_all(&f.0).into_iter().map(|b| b.name).collect();
        assert_eq!(names, ["demo"], "one bad manifest must not hide the good ones");
    }

    #[test]
    fn load_all_is_sorted_so_tournaments_are_reproducible() {
        let f = Fixture::new("sorted");
        for n in ["zed", "alpha", "mid"] {
            f.bot(
                n,
                &format!(r#"{{"name":"{n}","language":"l","strategy":"s","run":["true"]}}"#),
            );
        }
        let names: Vec<String> = load_all(&f.0).into_iter().map(|b| b.name).collect();
        assert_eq!(names, ["alpha", "mid", "zed"]);
    }
}
