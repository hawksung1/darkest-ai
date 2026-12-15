//! `dd-data-check [OPTIONS] [INSTALL_DIR]`
//!
//! Loads a Darkest Dungeon 1 install with `dd-data` and prints counts, issues
//! and unknown fields, so the parser can be validated against real files on
//! the user's PC. Read-only: nothing in the install folder is written.
//!
//! Exit codes: 0 loaded with no error-level issue, 1 loaded with errors (or
//! strict mode failed), 2 usage error or the directory could not be loaded.

use std::path::PathBuf;
use std::process::ExitCode;

use dd_data::econ::EconTables;
use dd_data::{
    LoadOptions, ProbeOptions, SummaryOptions, default_install_dir, load_dir_with, probe,
};

const USAGE: &str = "\
usage: dd-data-check [--strict] [--deny-unknown] [--max N] [INSTALL_DIR]
       dd-data-check --probe [--summary-only] [--max N] [INSTALL_DIR]
       dd-data-check --econ [--max N] [INSTALL_DIR]

Loads the Darkest Dungeon 1 data files under INSTALL_DIR and prints a summary.
INSTALL_DIR defaults to $DD_GAME_DIR, else the install found by Steam detection.

  --strict         exit 1 as soon as any error-level issue exists (prints the first)
  --deny-unknown   with --strict, unknown fields and records also fail
  --max N          items to list per section (default 15)
  --probe          check the parser's guessed semantics (target prefixes, .move order,
                   valueless keys, crit records, effect keys, JSON key names): prints the
                   parsed values, a PASS/UNKNOWN verdict per guess, then a compact redacted
                   PASTE-BACK SUMMARY (no names, ids or paths) to send back
  --summary-only   with --probe, print only the paste-back summary
  --econ           census of the economy data (curios, traps, obstacles, loot, upgrades,
                   quests, provisions, inventory): per file and table the record count and the
                   key NAMES with counts (never values), the rows the tolerant loader typed,
                   and the files it could not read. Paste the output back to fix the key aliases
  -h, --help       this text";

fn main() -> ExitCode {
    let mut opts = LoadOptions::default();
    let mut summary = SummaryOptions::default();
    let mut path: Option<PathBuf> = None;
    let mut probe_mode = false;
    let mut summary_only = false;
    let mut econ_mode = false;
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        match arg.to_string_lossy().as_ref() {
            "-h" | "--help" => {
                println!("{USAGE}");
                return ExitCode::SUCCESS;
            }
            "--strict" => opts.strict = true,
            "--probe" => probe_mode = true,
            "--summary-only" => summary_only = true,
            "--econ" => econ_mode = true,
            "--deny-unknown" => opts.deny_unknown = true,
            "--max" => match args
                .next()
                .and_then(|v| v.to_string_lossy().parse::<usize>().ok())
            {
                Some(n) => summary.max_items = n,
                None => {
                    eprintln!("--max needs a number\n{USAGE}");
                    return ExitCode::from(2);
                }
            },
            s if s.starts_with("--") => {
                eprintln!("unknown option {s}\n{USAGE}");
                return ExitCode::from(2);
            }
            _ if path.is_none() => path = Some(PathBuf::from(arg)),
            _ => {
                eprintln!("only one INSTALL_DIR is accepted\n{USAGE}");
                return ExitCode::from(2);
            }
        }
    }
    if summary_only && !probe_mode {
        eprintln!("--summary-only needs --probe\n{USAGE}");
        return ExitCode::from(2);
    }
    let Some(path) = path.or_else(default_install_dir).or_else(|| {
        dd_save::steam::detect_system(&dd_save::steam::SteamConfig::default()).game_dir
    }) else {
        eprintln!("Darkest Dungeon was not found: pass INSTALL_DIR or set DD_GAME_DIR\n{USAGE}");
        return ExitCode::from(2);
    };
    if econ_mode {
        if probe_mode || summary_only {
            eprintln!("--econ cannot be combined with --probe or --summary-only\n{USAGE}");
            return ExitCode::from(2);
        }
        let t = EconTables::load(&path);
        println!(
            "economy tables: curios {} hazards {} loot {} upgrades {} quest_rules {} provisions {} | issues {} | unreadable files {}",
            t.curios.len(),
            t.hazards.len(),
            t.loot.len(),
            t.upgrades.len(),
            t.quest_rules.len(),
            t.provisions.len(),
            t.issues.len(),
            t.census.unreadable.len()
        );
        print!("{}", t.census.render(summary.max_items.max(40)));
        return ExitCode::SUCCESS;
    }
    if probe_mode {
        return match load_dir_with(&path, &LoadOptions::default()) {
            Ok(data) => {
                let report = probe(
                    &data,
                    &ProbeOptions {
                        max_items: summary.max_items,
                    },
                );
                if !summary_only {
                    println!("{}", report.details);
                    println!("===== PASTE-BACK SUMMARY (copy everything between the lines) =====");
                }
                print!("{}", report.summary);
                if !summary_only {
                    println!("===== END OF PASTE-BACK SUMMARY =====");
                }
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("error: {e}");
                ExitCode::from(2)
            }
        };
    }
    match load_dir_with(&path, &opts) {
        Ok(data) => {
            print!("{}", data.summary(&summary));
            if data.report.error_count() > 0 {
                ExitCode::from(1)
            } else {
                ExitCode::SUCCESS
            }
        }
        Err(dd_data::Error::Strict { count, first }) => {
            eprintln!("strict mode: {count} error(s); first:\n  {first}");
            ExitCode::from(1)
        }
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(2)
        }
    }
}
