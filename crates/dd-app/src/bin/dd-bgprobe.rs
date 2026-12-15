//! `dd-bgprobe`: the background-input diagnostic (design
//! `docs/design/background-input.md`). Its OWN executable: it is not part of
//! `dd-advisor.exe`, not in the release zip (CI artifact `windows-bgprobe`
//! only, with its SHA-256 in the CI log and in every log line it writes), and
//! it exists only while the trial rules run (2026-12-26 unless renewed).
//!
//! The user runs it personally; agents never launch it and never write its
//! log. Windows only.

use std::process::ExitCode;

fn main() -> ExitCode {
    let args = match dd_app::bgprobe::parse(
        std::env::args().skip(1),
        dd_app::bgprobe::default_out_dir(),
    ) {
        Ok(a) => a,
        Err(e) => {
            if !e.is_empty() {
                eprintln!("error: {e}");
            }
            eprintln!("{}", dd_app::bgprobe::USAGE);
            return ExitCode::from(2);
        }
    };
    run(&args)
}

#[cfg(any(windows, feature = "win32-typecheck"))]
fn run(a: &dd_app::bgprobe::Args) -> ExitCode {
    use dd_ui::{Catalog, Message};
    let cat = Catalog::for_locale(&dd_ui::i18n::auto_locale("auto"));
    let game_dir = a
        .game_dir
        .clone()
        .unwrap_or_else(dd_app::paths::default_game_dir);
    if game_dir.as_os_str().is_empty() {
        eprintln!("{}", cat.tr(&Message::new("bgprobe-no-game")));
        return ExitCode::FAILURE;
    }
    if let Err(e) = dd_app::paths::check_out_dir(&a.out_dir, Some(&a.save_dir), &game_dir) {
        eprintln!(
            "{}",
            cat.tr(&Message::new("bgprobe-bad-out-dir").arg("error", e))
        );
        return ExitCode::from(2);
    }
    let root = dd_app::paths::detected_slot_root(&a.save_dir);
    dd_app::bgprobe_win::run(a, &game_dir, root.as_deref(), &cat)
}

#[cfg(not(any(windows, feature = "win32-typecheck")))]
fn run(_a: &dd_app::bgprobe::Args) -> ExitCode {
    let cat = dd_ui::Catalog::english();
    eprintln!("{}", cat.tr(&dd_ui::Message::new("bgprobe-windows-only")));
    ExitCode::from(2)
}
