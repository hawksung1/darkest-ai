//! `dd-save-dump <file>`: print a redacted summary of one decoded save file.
//!
//! Safe to run on your own saves and to paste the output into a bug report: it
//! prints no hero names, no estate name, no Steam ids and no paths (see
//! `dd_save::redact`). It only reads the file; it never writes anything.
//!
//! ```text
//! dd-save-dump persist.raid.json
//! dd-save-dump --allow-profile-0 persist.roster.json   # a path through profile_0
//! ```
//!
//! Copy the file out of the Steam folder first if you prefer: the tool also
//! works on a copy. Paths through `profile_0` (normally your real campaign) are
//! refused unless you pass `--allow-profile-0`.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};

use dd_save::folder::points_at_profile_zero;
use dd_save::redact::{echoable_file_name, redacted_summary};
use dd_save::{DecodeError, Document, SaveKind, fsio};

const USAGE: &str = "usage: dd-save-dump [--allow-profile-0] <persist.*.json>\n\
Prints a redacted summary (no names, no Steam ids, no paths) of one Darkest Dungeon save file.\n\
Read-only. Paths through profile_0 are refused unless --allow-profile-0 is given.";

/// Set while the vendored decoder runs. It can panic on a damaged file; that
/// panic is caught and reported as a normal error, so the default hook's
/// message (which names a source location and may quote offsets) is not printed.
static DECODING: AtomicBool = AtomicBool::new(false);

fn install_panic_hook() {
    std::panic::set_hook(Box::new(|_| {
        if !DECODING.load(Ordering::SeqCst) {
            // Never the payload or location: nothing from the save may leak.
            eprintln!("dd-save-dump: internal error (details withheld)");
        }
    }));
}

fn main() -> ExitCode {
    install_panic_hook();
    let mut allow_profile_0 = false;
    let mut file: Option<PathBuf> = None;
    for arg in std::env::args_os().skip(1) {
        match arg.to_str() {
            Some("--allow-profile-0") => allow_profile_0 = true,
            Some("-h" | "--help") => {
                println!("{USAGE}");
                return ExitCode::SUCCESS;
            }
            Some(flag) if flag.starts_with("--") => {
                eprintln!("unknown option\n{USAGE}");
                return ExitCode::from(2);
            }
            _ if file.is_none() => file = Some(PathBuf::from(arg)),
            _ => {
                eprintln!("expected exactly one file\n{USAGE}");
                return ExitCode::from(2);
            }
        }
    }
    let Some(path) = file else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    if !allow_profile_0 && points_at_profile_zero(&path) {
        eprintln!(
            "refusing: the path goes through profile_0 (normally the real campaign).\n\
             Copy the file elsewhere, or pass --allow-profile-0 to read it anyway (read-only)."
        );
        return ExitCode::from(3);
    }
    match run(&path) {
        Ok(text) => {
            print!("{text}");
            ExitCode::SUCCESS
        }
        Err(message) => {
            // Messages never include the path.
            eprintln!("dd-save-dump: {message}");
            ExitCode::FAILURE
        }
    }
}

fn run(path: &Path) -> Result<String, String> {
    let bytes =
        fsio::read_file(path).map_err(|e| format!("cannot read the file ({})", e.kind()))?;
    DECODING.store(true, Ordering::SeqCst);
    let decoded = Document::from_bytes(&bytes);
    DECODING.store(false, Ordering::SeqCst);
    let doc = decoded.map_err(|e| match e {
        DecodeError::UnknownField(name) => match dd_save::redact::safe_id(&name) {
            Some(safe) => {
                format!("cannot identify the type of field `{safe}` (newer than the decoder)")
            }
            None => "cannot identify the type of a field (newer than the decoder)".to_owned(),
        },
        other => other.to_string(),
    })?;
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .and_then(echoable_file_name);
    let kind = name.map(SaveKind::from_file_name);
    let mut text = String::new();
    if let Some(name) = name {
        text.push_str(&format!("file: {name}\n"));
    }
    text.push_str(&redacted_summary(&doc, kind.as_ref(), bytes.len()));
    Ok(text)
}
