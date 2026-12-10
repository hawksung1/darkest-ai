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

use dd_data::{LoadOptions, SummaryOptions, default_install_dir, load_dir_with};

const USAGE: &str = "\
usage: dd-data-check [--strict] [--deny-unknown] [--max N] [INSTALL_DIR]

Loads the Darkest Dungeon 1 data files under INSTALL_DIR and prints a summary.
INSTALL_DIR defaults to $DD_GAME_DIR, else F:\\steam\\steamapps\\common\\DarkestDungeon.

  --strict         exit 1 as soon as any error-level issue exists (prints the first)
  --deny-unknown   with --strict, unknown fields and records also fail
  --max N          items to list per section (default 15)
  -h, --help       this text";

fn main() -> ExitCode {
    let mut opts = LoadOptions::default();
    let mut summary = SummaryOptions::default();
    let mut path: Option<PathBuf> = None;
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        match arg.to_string_lossy().as_ref() {
            "-h" | "--help" => {
                println!("{USAGE}");
                return ExitCode::SUCCESS;
            }
            "--strict" => opts.strict = true,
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
    let path = path.unwrap_or_else(default_install_dir);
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
