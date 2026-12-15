//! `dd-advisor bg-probe`: the Windows runner (design
//! `docs/design/background-input.md`; the pure rules and numbers are in
//! `bgprobe`, the message core in `dd_ui::bgmsg`).
//!
//! One run = one step = one hardware F10 press:
//! 1. validate (trial not expired, spare slot, one verified DD1 process);
//! 2. install the listen-only hook, tell the user what to do, wait;
//! 3. the user presses F10 with the game in front, then puts another window
//!    in front of the game (the game must stay visible and NOT minimized);
//! 4. once the game has been in the background for 1 s: two window captures
//!    150 ms apart (the noise floor), every precondition (`bgprobe::blockers`);
//! 5. [`dd_ui::bgmsg::send`] with the press turned into a single-use permit;
//! 6. one capture 500 ms later; numbers only into
//!    `<out-dir>/bg-probe.jsonl`; nothing else is stored.
//!
//! Never sends keyboard input, never moves the cursor, never changes focus or
//! activation, never reads a save file. Unverified until run on the user's PC
//! (rule 8): `docs/phase0-recon.md` E-BG.

use std::io::Write;
use std::path::Path;
use std::process::ExitCode;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use dd_ui::bgmsg::{BgPermit, BgWindow, ProbeStep, Refusal, SendError, Witness, send};
use dd_ui::control::StartKeyEvent;
use dd_ui::win32::bgpost::Win32Poster;
use dd_ui::win32::safety::StartKeyHook;
use dd_ui::win32::{self, GameWindow};

use crate::bgprobe::{
    Args, BG_PROBE_EXPIRES_MS, CLIENT, Facts, JsonLine, Metrics, blockers, click_verdict,
    client_point, diff_frames, plan_point, prior_hover_ok, region_around, registry_entry,
    spare_slot_ok, verdict,
};
use crate::screen::{self, Context, Frame, PixelOrder};

const LOG_NAME: &str = "bg-probe.jsonl";
/// The game must have stayed out of the front this long before anything is sent.
const BACKGROUND_SETTLE: Duration = Duration::from_secs(1);
/// A press older than this without the game going to the background is dropped
/// (the permit itself lives 30 s).
const PRESS_BUDGET: Duration = Duration::from_secs(25);
/// Gap between the two "before" captures (the noise floor).
const NOISE_GAP: Duration = Duration::from_millis(150);
/// How long after the send the "after" capture is taken.
const REACT_WAIT: Duration = Duration::from_millis(500);
/// A capture that takes longer is abandoned.
const CAPTURE_TIMEOUT: Duration = Duration::from_secs(2);

fn now_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

/// `PrintWindow` can block on a busy window: run it on a thread and give up
/// after [`CAPTURE_TIMEOUT`].
fn capture(gw: GameWindow, w: i32, h: i32) -> Result<Vec<u8>, String> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(win32::capture_window_client(gw, w, h));
    });
    match rx.recv_timeout(CAPTURE_TIMEOUT) {
        Ok(Ok(px)) => Ok(px),
        Ok(Err(e)) => Err(e.to_string()),
        Err(_) => Err("capture timed out".into()),
    }
}

fn read_screen(px: &[u8], w: i32, h: i32) -> Option<screen::ScreenRead> {
    let (w, h) = (u32::try_from(w).ok()?, u32::try_from(h).ok()?);
    Some(screen::read(&Frame {
        width: w,
        height: h,
        order: PixelOrder::Bgra,
        pixels: px,
    }))
}

/// The live checks asked before every message.
struct Live<'a> {
    gw: GameWindow,
    game_dir: &'a str,
    stop_path: Option<&'a Path>,
    hook: &'a mut StartKeyHook,
}

impl Witness for Live<'_> {
    fn now(&self) -> Instant {
        Instant::now()
    }

    fn sleep(&mut self, d: Duration) {
        std::thread::sleep(d);
    }

    fn check(&mut self, w: &BgWindow) -> Result<(), Refusal> {
        if crate::start::stop_file_present(self.stop_path) {
            return Err(Refusal::StopRequested);
        }
        for ev in self.hook.poll() {
            if matches!(ev, StartKeyEvent::Cancel { .. }) {
                return Err(Refusal::StopRequested);
            }
        }
        // The stop chord is only heard through the hook: a dead hook = stop.
        if !self.hook.is_alive() {
            return Err(Refusal::Other("stop_hook_not_running"));
        }
        if self.gw.0 != w.hwnd {
            return Err(Refusal::WindowChanged);
        }
        let Some(g) = self.gw.geometry() else {
            return Err(Refusal::WindowChanged);
        };
        if self.gw.process_identity() != Some((w.pid, w.start_ms))
            || !self
                .gw
                .process_image()
                .is_some_and(|img| dd_save::steam::is_dd1_image(&img, self.game_dir))
        {
            return Err(Refusal::WindowChanged);
        }
        if !g.state.visible || g.minimized {
            return Err(Refusal::WindowNotReady);
        }
        if g.state.foreground_is_game {
            return Err(Refusal::GameInFront);
        }
        Ok(())
    }
}

fn append_log(out_dir: &Path, line: &str) -> std::io::Result<()> {
    std::fs::create_dir_all(out_dir)?;
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(out_dir.join(LOG_NAME))?;
    writeln!(f, "{line}")
}

fn slot_quiet_now(root: Option<&Path>, since_ms: u128) -> bool {
    // The D-064 listing (names and times only) is allowed only before its
    // exception expires; at or after it nothing is listed and the answer is
    // "not quiet" (fail closed).
    now_ms() < BG_PROBE_EXPIRES_MS
        && root.is_some_and(|r| crate::slot_quiet::other_slots_quiet(r, "profile_1", since_ms))
}

fn ctx_name(c: Option<Context>) -> &'static str {
    c.map_or("unread", Context::name)
}

/// Runs the probe. `slot_root` is the detected Steam save folder that holds
/// the slot (or `None`: the gate stays shut); `out_dir` was already checked
/// not to lie inside the save or game folders.
pub fn run(args: &Args, game_dir: &Path, slot_root: Option<&Path>) -> ExitCode {
    let t_start_ms = now_ms();
    if t_start_ms >= BG_PROBE_EXPIRES_MS {
        eprintln!(
            "bg-probe: the trial rules have expired (2026-12-26); it needs a renewed decision"
        );
        return ExitCode::FAILURE;
    }
    if !spare_slot_ok(&args.save_dir) {
        eprintln!("bg-probe: --save-dir must be the spare slot profile_1 (never profile_0)");
        return ExitCode::from(2);
    }
    let Some(point_norm) = plan_point(args) else {
        eprintln!("bg-probe: the target has no verified position");
        return ExitCode::from(2);
    };
    let dpi_aware = win32::enable_per_monitor_dpi_awareness() || win32::per_monitor_dpi_aware();
    let game_dir_s = game_dir.to_string_lossy().into_owned();
    let Some(gw) = GameWindow::find_dd1(&game_dir_s) else {
        eprintln!("bg-probe: no single running Darkest Dungeon process with a window");
        return ExitCode::FAILURE;
    };
    let Some((pid, start_ms)) = gw.process_identity() else {
        eprintln!("bg-probe: cannot read the game process identity");
        return ExitCode::FAILURE;
    };
    let stop_path = crate::start::stop_file_path();
    let mut hook = match StartKeyHook::install() {
        Ok(h) => h,
        Err(e) => {
            eprintln!("bg-probe: the F10 listener could not be installed ({e}); nothing is sent");
            return ExitCode::FAILURE;
        }
    };
    eprintln!(
        "bg-probe {} ({}): 1) bring the game to the front and press F10 once; 2) within {} s put \
         another window in front of the game (do NOT minimize it) and leave the mouse alone. \
         Exactly one {} will be sent. Stop at any time: Ctrl+Shift+Backspace, Pause, or create the STOP file.",
        args.step.name(),
        args.note,
        PRESS_BUDGET.as_secs(),
        args.step.name()
    );

    let deadline = Instant::now() + Duration::from_secs(args.wait_secs);
    let mut press = None;
    let mut press_seen = Instant::now();
    let mut bg_since: Option<Instant> = None;
    let press = loop {
        if Instant::now() >= deadline {
            eprintln!(
                "bg-probe: timed out waiting for F10 and the background state; nothing was sent"
            );
            return ExitCode::FAILURE;
        }
        if !hook.is_alive() {
            eprintln!("bg-probe: the hook stopped; nothing was sent");
            return ExitCode::FAILURE;
        }
        for ev in hook.poll() {
            match ev {
                StartKeyEvent::Cancel { .. } => {
                    eprintln!("bg-probe: stop chord seen; nothing was sent");
                    return ExitCode::FAILURE;
                }
                StartKeyEvent::Press(p) if press.is_none() => {
                    press = Some(p);
                    press_seen = Instant::now();
                    eprintln!(
                        "bg-probe: F10 accepted; now put another window in front of the game"
                    );
                }
                _ => {}
            }
        }
        if crate::start::stop_file_present(stop_path.as_deref()) {
            eprintln!("bg-probe: STOP file present; nothing was sent");
            return ExitCode::FAILURE;
        }
        if press.is_some() {
            if press_seen.elapsed() > PRESS_BUDGET {
                eprintln!(
                    "bg-probe: the game never went to the background in time; nothing was sent"
                );
                return ExitCode::FAILURE;
            }
            let in_bg = gw
                .geometry()
                .is_some_and(|g| !g.state.foreground_is_game && g.state.visible && !g.minimized);
            if in_bg {
                let since = *bg_since.get_or_insert_with(Instant::now);
                if since.elapsed() >= BACKGROUND_SETTLE {
                    break press.take().expect("press is some");
                }
            } else {
                bg_since = None;
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    };

    // From here the press is spent whatever happens.
    let Some(g) = gw.geometry() else {
        eprintln!("bg-probe: the game window is gone");
        return ExitCode::FAILURE;
    };
    let (cw, ch) = (g.client.width(), g.client.height());
    let mut line = JsonLine::new();
    line.int("v", 1u8)
        .uint("ts_ms", now_ms())
        .str("step", args.step.name())
        .str("note", &args.note)
        .str("target", args.target.map_or("-", |t| t.name))
        .int("pid", pid)
        .int("start_ms", start_ms)
        .int("hwnd", gw.0 as i128)
        .str("class", gw.class_name().as_deref().unwrap_or("unread"))
        .int("client_w", cw)
        .int("client_h", ch)
        .int("dpi", g.dpi)
        .bool("cloaked", g.state.cloaked)
        .bool("fg_game_at_check", g.state.foreground_is_game);

    let before1 = capture(gw, cw, ch);
    std::thread::sleep(NOISE_GAP);
    let before2 = capture(gw, cw, ch);
    let (b1, b2) = match (&before1, &before2) {
        (Ok(a), Ok(b)) => (Some(a), Some(b)),
        _ => (None, None),
    };
    let read_before = b2.and_then(|px| read_screen(px, cw, ch));
    let log_text = std::fs::read_to_string(args.out_dir.join(LOG_NAME)).unwrap_or_default();
    let facts = Facts {
        now_ms: now_ms(),
        spare_slot: true,
        slot_root_detected: slot_root.is_some(),
        other_slots_quiet: slot_quiet_now(slot_root, t_start_ms),
        stop_file: crate::start::stop_file_present(stop_path.as_deref()),
        per_monitor_dpi_aware: dpi_aware,
        dpi: g.dpi,
        client: (cw, ch),
        visible: g.state.visible,
        minimized: g.minimized,
        foreground_is_game: g.state.foreground_is_game,
        identity_ok: gw.process_identity() == Some((pid, start_ms)),
        image_ok: gw
            .process_image()
            .is_some_and(|img| dd_save::steam::is_dd1_image(&img, &game_dir_s)),
        capture_ok: b1.is_some() && b2.is_some(),
        screen: read_before.map(|r| r.context),
        popup_button: read_before.and_then(|r| r.popup_button),
        prior_hover_ok: prior_hover_ok(&log_text, pid, start_ms, now_ms()),
    };
    let blocked = blockers(args.step, args.target.as_ref(), &facts);
    line.str("ctx_before", ctx_name(facts.screen));
    if !blocked.is_empty() {
        let list = blocked
            .iter()
            .map(|b| format!("\"{b}\""))
            .collect::<Vec<_>>()
            .join(",");
        line.bool("sent", false)
            .raw("blockers", &format!("[{list}]"));
        finish_log(&args.out_dir, &line);
        eprintln!(
            "bg-probe: nothing was sent; blocked by: {}",
            blocked.join(", ")
        );
        return ExitCode::FAILURE;
    }
    let (Some(b1), Some(b2)) = (b1, b2) else {
        return ExitCode::FAILURE; // covered by `capture_ok`
    };

    let point = client_point(point_norm, (cw, ch));
    let region = region_around(point, (cw, ch));
    line.raw(
        "point_norm",
        &format!("[{:.4},{:.4}]", point_norm.0, point_norm.1),
    )
    .raw("point_px", &format!("[{},{}]", point.0, point.1))
    .raw(
        "region",
        &format!("[{},{},{},{}]", region.x0, region.y0, region.x1, region.y1),
    );
    if let Some(t) = args.target.as_ref()
        && registry_entry(t).is_none()
    {
        line.bool("sent", false)
            .str("send_result", "target_not_verified");
        finish_log(&args.out_dir, &line);
        return ExitCode::FAILURE;
    }

    let window = BgWindow {
        hwnd: gw.0,
        pid,
        start_ms,
    };
    let permit = match BgPermit::from_press(press, args.step, window, point, CLIENT) {
        Ok(p) => p,
        Err(e) => {
            line.bool("sent", false)
                .str("send_result", &format!("permit_{e:?}"));
            finish_log(&args.out_dir, &line);
            eprintln!("bg-probe: no permit ({e:?}); nothing was sent");
            return ExitCode::FAILURE;
        }
    };
    let mut witness = Live {
        gw,
        game_dir: &game_dir_s,
        stop_path: stop_path.as_deref(),
        hook: &mut hook,
    };
    let sent = send(permit, &mut Win32Poster, &mut witness);
    let (posted, send_result) = match &sent {
        Ok(r) => (r.posted.clone(), "ok".to_string()),
        Err(SendError::Expired) => (vec![], "expired".to_string()),
        Err(SendError::Refused { why, posted, .. }) => (posted.clone(), format!("refused_{why:?}")),
        Err(SendError::Post {
            err,
            posted,
            up_failed,
            ..
        }) => (
            posted.clone(),
            format!("post_failed_{}_up_failed_{up_failed}", err.code),
        ),
    };
    let names = posted
        .iter()
        .map(|m| format!("\"{}\"", m.name()))
        .collect::<Vec<_>>()
        .join(",");
    line.bool("sent", !posted.is_empty())
        .raw("posted", &format!("[{names}]"))
        .str("send_result", &send_result);

    std::thread::sleep(REACT_WAIT);
    let after = capture(gw, cw, ch);
    let geom_after = gw.geometry();
    line.bool(
        "fg_game_after",
        geom_after.is_some_and(|g| g.state.foreground_is_game),
    );
    let (verd, reason, ctx_after) = match &after {
        Ok(a) => {
            let ctx_after = read_screen(a, cw, ch).map(|r| r.context);
            let m = (
                diff_frames(b1, b2, cw, ch, region, false),
                diff_frames(b2, a, cw, ch, region, false),
                diff_frames(b1, b2, cw, ch, region, true),
                diff_frames(b2, a, cw, ch, region, true),
            );
            match m {
                (Some(rn), Some(ra), Some(on), Some(oa)) => {
                    line.diff("region_noise", &rn)
                        .diff("region_after", &ra)
                        .diff("outside_noise", &on)
                        .diff("outside_after", &oa);
                    let base = verdict(&Metrics {
                        region_noise: rn,
                        region_after: ra,
                        outside_noise: on,
                        outside_after: oa,
                    });
                    let v = match (args.step, facts.screen, ctx_after) {
                        (ProbeStep::Click, Some(b), Some(a)) => click_verdict(base, b, a),
                        _ => base,
                    };
                    (v.0.name(), v.1, ctx_after)
                }
                _ => ("inconclusive", "frame_size_mismatch", ctx_after),
            }
        }
        Err(e) => {
            line.str("after_capture_error", e);
            ("inconclusive", "after_capture_failed", None)
        }
    };
    line.str("ctx_after", ctx_name(ctx_after))
        .str("verdict", verd)
        .str("reason", reason)
        .bool("others_quiet_after", slot_quiet_now(slot_root, t_start_ms));
    finish_log(&args.out_dir, &line);
    eprintln!(
        "bg-probe {}: sent {} message(s) ({send_result}); verdict {verd} ({reason}); log {}",
        args.step.name(),
        posted.len(),
        args.out_dir.join(LOG_NAME).display()
    );
    if sent.is_ok() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn finish_log(out_dir: &Path, line: &JsonLine) {
    if let Err(e) = append_log(out_dir, &line.build()) {
        eprintln!("bg-probe: could not write the log: {e}");
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn the_runner_lists_other_slots_only_before_the_trial_expires() {
        // Source-level pin, like the F10 tracker's: the one listing call of
        // this file sits behind the expiry comparison.
        let src = include_str!("bgprobe_win.rs").replace("\r\n", "\n");
        let prod = &src[..src.find("#[cfg(test)]\nmod tests").unwrap()];
        assert_eq!(prod.matches("slot_quiet::other_slots_quiet(").count(), 1);
        assert!(prod.contains(
            "now_ms() < BG_PROBE_EXPIRES_MS\n        && root.is_some_and(|r| crate::slot_quiet::other_slots_quiet("
        ));
    }

    #[test]
    fn the_runner_sends_only_through_the_permit_core() {
        let src = include_str!("bgprobe_win.rs");
        let prod = &src[..src.find("#[cfg(test)]\nmod tests").unwrap()];
        assert_eq!(prod.matches("send(permit,").count(), 1);
        assert_eq!(prod.matches("Win32Poster").count(), 2); // use + the call
    }
}
