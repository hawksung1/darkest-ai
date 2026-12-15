//! `dd-bgprobe`: the Windows runner (design `docs/design/background-input.md`;
//! the pure rules and numbers are in `bgprobe`, the message core in
//! `dd_ui::bgmsg`, the one OS call behind `dd_ui::win32::bgpost`).
//!
//! One run = one step = one hardware F10 press:
//! 1. validate (trial not expired, spare slot, one verified DD1 process, no
//!    other F10 listener);
//! 2. install the listen-only hook, tell the user what to do, wait;
//! 3. the user presses F10 with the game in front (the screen is read then),
//!    then puts another window in front of the game (the game must stay
//!    visible and NOT minimized) and keeps the real cursor off the game;
//! 4. once the game has been in the background for 1 s: two window captures
//!    150 ms apart (the noise floor), every precondition (`bgprobe::blockers`),
//!    the screen must still be what it was at F10;
//! 5. the press becomes a single-use permit and `send_with_permit` sends;
//! 6. one capture 500 ms later; numbers only into
//!    `<out-dir>/bg-probe.jsonl`; nothing else is stored.
//!
//! Never sends keyboard input, never moves the cursor (it only READS the
//! cursor position), never changes focus or activation, never reads a save
//! file. Agents never run it and never write its log (design section 7).
//! Unverified until run on the user's PC (rule 8): `docs/phase0-recon.md`
//! E-BG.

use std::io::Write;
use std::path::Path;
use std::process::ExitCode;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use dd_ui::bgmsg::{BgPermit, BgWindow, ProbeStep, Refusal, SendError, Witness};
use dd_ui::control::StartKeyEvent;
use dd_ui::win32::bgpost::send_with_permit;
use dd_ui::win32::safety::StartKeyHook;
use dd_ui::win32::{self, GameWindow};
use dd_ui::{Catalog, Message};

use crate::bgprobe::{
    Args, BG_PROBE_EXPIRES_MS, CLIENT, CursorRead, Facts, JsonLine, Metrics, WitnessFacts,
    blockers, click_verdict, client_point, diff_frames, plan_point, point_in_region,
    prior_hover_ok, region_around, registry_entry, sanitize_class, sha256_hex, spare_slot_ok,
    verdict, witness_decision,
};
use crate::screen::{self, Context, Frame, PixelOrder, PopupButton};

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

fn say(cat: &Catalog, m: Message) {
    eprintln!("{}", cat.tr(&m));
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

/// The stop chord or the STOP file, polled from anywhere in the run.
struct Stops<'a> {
    hook: &'a mut StartKeyHook,
    stop_path: Option<&'a Path>,
}

impl Stops<'_> {
    /// Drains the hook; true when a stop chord was seen.
    fn chord(&mut self) -> bool {
        self.hook
            .poll()
            .into_iter()
            .any(|ev| matches!(ev, StartKeyEvent::Cancel { .. }))
    }

    fn file(&self) -> bool {
        crate::start::stop_file_present(self.stop_path)
    }

    /// Any stop, or a dead hook (the chord is only heard through it).
    fn any(&mut self) -> bool {
        let chord = self.chord();
        chord || self.file() || !self.hook.is_alive()
    }

    /// Sleeps `total` in short slices, polling; true when a stop came.
    fn sleep(&mut self, total: Duration) -> bool {
        let end = Instant::now() + total;
        while Instant::now() < end {
            if self.any() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        self.any()
    }
}

/// The live checks asked before every message.
struct Live<'a> {
    gw: GameWindow,
    game_dir: &'a str,
    stops: Stops<'a>,
}

impl Witness for Live<'_> {
    fn now(&self) -> Instant {
        Instant::now()
    }

    fn sleep(&mut self, d: Duration) {
        std::thread::sleep(d);
    }

    fn check(&mut self, w: &BgWindow) -> Result<(), Refusal> {
        let stop_chord = self.stops.chord();
        let g = self.gw.geometry();
        let facts = WitnessFacts {
            stop_file: self.stops.file(),
            stop_chord,
            hook_alive: self.stops.hook.is_alive(),
            hwnd_matches: self.gw.0 == w.hwnd,
            geometry_present: g.is_some(),
            identity_ok: self.gw.process_identity() == Some((w.pid, w.start_ms)),
            image_ok: self
                .gw
                .process_image()
                .is_some_and(|img| dd_save::steam::is_dd1_image(&img, self.game_dir)),
            visible: g.is_some_and(|g| g.state.visible),
            minimized: g.is_none_or(|g| g.minimized),
            client: g.map_or((0, 0), |g| (g.client.width(), g.client.height())),
            dpi: g.map_or(0, |g| g.dpi),
            foreground_known: win32::foreground_window_present(),
            foreground_is_game: g.is_none_or(|g| g.state.foreground_is_game),
            cursor: cursor_read(self.gw.cursor_facts()),
        };
        witness_decision(&facts)
    }
}

/// The window layer's cursor facts as the pure reading (`None` = unreadable).
fn cursor_read(c: Option<win32::CursorFacts>) -> CursorRead {
    c.map_or(CursorRead::Unreadable, |c| CursorRead::At {
        in_client: c.in_client,
        over_game_process: c.over_game_process,
    })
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

fn finish_log(cat: &Catalog, out_dir: &Path, line: &JsonLine) {
    if let Err(e) = append_log(out_dir, &line.build()) {
        say(cat, Message::new("bgprobe-log-failed").arg("error", e));
    }
}

/// A hash of the running executable, to match a log line to a CI-built file.
fn own_exe_sha256() -> String {
    std::env::current_exe()
        .ok()
        .and_then(|p| std::fs::read(p).ok())
        .map_or_else(|| "unreadable".to_owned(), |b| sha256_hex(&b))
}

/// Runs the probe. `slot_root` is the detected Steam save folder that holds
/// the slot (or `None`: the gate stays shut); `out_dir` was already checked
/// not to lie inside the save or game folders.
pub fn run(args: &Args, game_dir: &Path, slot_root: Option<&Path>, cat: &Catalog) -> ExitCode {
    let t_start_ms = now_ms();
    if t_start_ms >= BG_PROBE_EXPIRES_MS {
        say(cat, Message::new("bgprobe-expired"));
        return ExitCode::FAILURE;
    }
    if !spare_slot_ok(&args.save_dir) {
        say(cat, Message::new("bgprobe-not-spare"));
        return ExitCode::from(2);
    }
    let Some(point_norm) = plan_point(args) else {
        say(cat, Message::new("bgprobe-no-position"));
        return ExitCode::from(2);
    };
    let dpi_aware = win32::enable_per_monitor_dpi_awareness() || win32::per_monitor_dpi_aware();
    let game_dir_s = game_dir.to_string_lossy().into_owned();
    let Some(gw) = GameWindow::find_dd1(&game_dir_s) else {
        say(cat, Message::new("bgprobe-no-window"));
        return ExitCode::FAILURE;
    };
    let Some((pid, start_ms)) = gw.process_identity() else {
        say(cat, Message::new("bgprobe-no-identity"));
        return ExitCode::FAILURE;
    };
    let stop_path = crate::start::stop_file_path();
    // One F10 listener at a time (creating the mark and testing for an
    // existing one is one atomic call).
    let Some(_mark) = win32::ListenerMark::create() else {
        say(cat, Message::new("bgprobe-other-listener"));
        return ExitCode::FAILURE;
    };
    let mut hook = match StartKeyHook::install() {
        Ok(h) => h,
        Err(e) => {
            say(cat, Message::new("bgprobe-hook-failed").arg("error", e));
            return ExitCode::FAILURE;
        }
    };
    say(
        cat,
        Message::new("bgprobe-instructions")
            .arg("step", args.step.name())
            .arg("note", &args.note)
            .arg("secs", PRESS_BUDGET.as_secs()),
    );

    let deadline = Instant::now() + Duration::from_secs(args.wait_secs);
    let mut press = None;
    let mut press_seen = Instant::now();
    let mut at_press: (Option<Context>, Option<PopupButton>) = (None, None);
    let mut bg_since: Option<Instant> = None;
    let press = loop {
        if Instant::now() >= deadline {
            say(cat, Message::new("bgprobe-timeout"));
            return ExitCode::FAILURE;
        }
        if !hook.is_alive() {
            say(cat, Message::new("bgprobe-hook-stopped"));
            return ExitCode::FAILURE;
        }
        for ev in hook.poll() {
            match ev {
                StartKeyEvent::Cancel { .. } => {
                    say(cat, Message::new("bgprobe-stop-chord"));
                    return ExitCode::FAILURE;
                }
                StartKeyEvent::Press(p) if press.is_none() => {
                    press = Some(p);
                    press_seen = Instant::now();
                    // What the user saw when pressing F10 (game in front).
                    if let Some(g) = gw.geometry()
                        && let Ok(px) = capture(gw, g.client.width(), g.client.height())
                        && let Some(r) = read_screen(&px, g.client.width(), g.client.height())
                    {
                        at_press = (Some(r.context), r.popup_button);
                    }
                    say(cat, Message::new("bgprobe-f10-accepted"));
                }
                _ => {}
            }
        }
        if crate::start::stop_file_present(stop_path.as_deref()) {
            say(cat, Message::new("bgprobe-stop-file"));
            return ExitCode::FAILURE;
        }
        if press.is_some() {
            if press_seen.elapsed() > PRESS_BUDGET {
                say(cat, Message::new("bgprobe-bg-timeout"));
                return ExitCode::FAILURE;
            }
            let in_bg = gw
                .geometry()
                .is_some_and(|g| !g.state.foreground_is_game && g.state.visible && !g.minimized)
                && win32::foreground_window_present();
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
    let mut stops = Stops {
        hook: &mut hook,
        stop_path: stop_path.as_deref(),
    };
    let Some(g) = gw.geometry() else {
        say(cat, Message::new("bgprobe-window-gone"));
        return ExitCode::FAILURE;
    };
    let (cw, ch) = (g.client.width(), g.client.height());
    let mut line = JsonLine::new();
    line.int("v", 1u8)
        .uint("ts_ms", now_ms())
        .str("exe_sha256", &own_exe_sha256())
        .str("step", args.step.name())
        .str("note", &args.note)
        .str("target", args.target.map_or("-", |t| t.name))
        .int("pid", pid)
        .int("start_ms", start_ms)
        .int("hwnd", gw.0 as i128)
        .str("class", &sanitize_class(gw.class_name().as_deref()))
        .int("client_w", cw)
        .int("client_h", ch)
        .int("dpi", g.dpi)
        .bool("cloaked", g.state.cloaked)
        .bool("fg_game_at_check", g.state.foreground_is_game);

    // Captures, with the stop devices polled in between (review A7).
    let before1 = capture(gw, cw, ch);
    if stops.sleep(NOISE_GAP) {
        say(cat, Message::new("bgprobe-stopped-early"));
        return ExitCode::FAILURE;
    }
    let before2 = capture(gw, cw, ch);
    if stops.any() {
        say(cat, Message::new("bgprobe-stopped-early"));
        return ExitCode::FAILURE;
    }
    let (b1, b2) = match (&before1, &before2) {
        (Ok(a), Ok(b)) => (Some(a), Some(b)),
        _ => (None, None),
    };
    let read_before = b2.and_then(|px| read_screen(px, cw, ch));
    let cursor = gw.cursor_facts();
    let target_name = args.target.map_or("-", |t| t.name);
    let log_text = std::fs::read_to_string(args.out_dir.join(LOG_NAME)).unwrap_or_default();
    let point = client_point(point_norm, (cw, ch));
    let region = region_around(point, (cw, ch));
    let facts = Facts {
        now_ms: now_ms(),
        spare_slot: true,
        slot_root_detected: slot_root.is_some(),
        other_slots_quiet: slot_quiet_now(slot_root, t_start_ms),
        stop_file: stops.file(),
        other_listener: false,
        per_monitor_dpi_aware: dpi_aware,
        dpi: g.dpi,
        client: (cw, ch),
        visible: g.state.visible,
        minimized: g.minimized,
        foreground_known: win32::foreground_window_present(),
        foreground_is_game: g.state.foreground_is_game,
        identity_ok: gw.process_identity() == Some((pid, start_ms)),
        image_ok: gw
            .process_image()
            .is_some_and(|img| dd_save::steam::is_dd1_image(&img, &game_dir_s)),
        capture_ok: b1.is_some() && b2.is_some(),
        cursor: cursor_read(cursor),
        screen: read_before.map(|r| r.context),
        popup_button: read_before.and_then(|r| r.popup_button),
        screen_at_press: at_press.0,
        popup_button_at_press: at_press.1,
        prior_hover_ok: prior_hover_ok(&log_text, pid, start_ms, target_name, now_ms()),
    };
    line.bool("cursor_over_game", facts.cursor.over_game())
        .bool(
            "cursor_in_region",
            cursor.is_some_and(|c| point_in_region(c.client, region)),
        )
        .str("ctx_at_press", ctx_name(at_press.0))
        .str("ctx_before", ctx_name(facts.screen));
    let blocked = blockers(args.step, args.target.as_ref(), &facts);
    if !blocked.is_empty() {
        let list = blocked
            .iter()
            .map(|b| format!("\"{b}\""))
            .collect::<Vec<_>>()
            .join(",");
        line.bool("sent", false)
            .raw("blockers", &format!("[{list}]"));
        finish_log(cat, &args.out_dir, &line);
        say(
            cat,
            Message::new("bgprobe-blocked").arg("list", blocked.join(", ")),
        );
        return ExitCode::FAILURE;
    }
    let (Some(b1), Some(b2)) = (b1, b2) else {
        return ExitCode::FAILURE; // covered by `capture_ok`
    };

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
        finish_log(cat, &args.out_dir, &line);
        say(cat, Message::new("bgprobe-target-unverified"));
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
            finish_log(cat, &args.out_dir, &line);
            say(
                cat,
                Message::new("bgprobe-no-permit").arg("error", format!("{e:?}")),
            );
            return ExitCode::FAILURE;
        }
    };
    let mut witness = Live {
        gw,
        game_dir: &game_dir_s,
        stops,
    };
    let sent = send_with_permit(permit, &mut witness);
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
    finish_log(cat, &args.out_dir, &line);
    say(
        cat,
        Message::new("bgprobe-result")
            .arg("step", args.step.name())
            .arg("count", posted.len())
            .arg("result", &send_result)
            .arg("verdict", verd)
            .arg("reason", reason)
            .arg("log", args.out_dir.join(LOG_NAME).display()),
    );
    if sent.is_ok() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
