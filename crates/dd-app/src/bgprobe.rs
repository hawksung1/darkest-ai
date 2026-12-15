//! `dd-advisor bg-probe` (diagnostic, Windows runner is the sibling `_win` module): the
//! platform-neutral half. Design: `docs/design/background-input.md`.
//!
//! The probe asks one question: does Darkest Dungeon react to mouse input
//! that arrives as window messages while its window is NOT in front? It
//! sends ONE hover (step `hover`) or, after a hover that visibly worked, ONE
//! click on a known harmless button (step `click`), each confirmed by its own
//! hardware F10 press, and logs only numbers: the difference between window
//! captures taken before and after, in the region around the point and
//! outside it, next to the same difference between two captures taken before
//! (the animation/noise floor). No image is stored; the log is one JSON line
//! per run under the gitignored `logs/` folder.
//!
//! Nothing in this module touches the OS. The input path is
//! `dd_ui::bgmsg` (core, tested with mocks) + the poster in dd_ui win32 (the one
//! OS call). The probe is not part of the Actuator and is not wired into
//! `dd-act`, the gate or the heartbeat.

use std::path::PathBuf;

use dd_ui::bgmsg::{ProbeStep, Refusal};
use dd_ui::clickables::{Clickable, ScreenContext, registry};

use crate::screen::{Context, PopupButton};

/// The probe's trial rules end with the other trial rules (D-064/D-076/D-081:
/// 2026-12-26 00:00 KST) unless a recorded decision renews them.
pub const BG_PROBE_EXPIRES_MS: u128 = crate::start::F10_EXPIRES_MS;

/// The only client size the probe maps points for (the measured one).
pub const CLIENT: (i32, i32) = (1280, 720);
/// 100 % display scaling (the only measured one).
pub const DPI_100: u32 = 96;

/// A click needs a hover that visibly worked within this long, for the same
/// game process.
pub const PRIOR_HOVER_MAX_AGE_MS: u128 = 24 * 60 * 60 * 1000;

/// Half-extent of the compared region around the point, as a fraction of the
/// client size (about 154 x 130 px at 1280x720) [placeholder, unmeasured].
pub const REGION_HALF: (f64, f64) = (0.06, 0.09);
/// A pixel counts as changed when any colour channel differs by more.
pub const CHANGED_PIXEL_DELTA: u8 = 16;
/// Verdict thresholds [placeholders, unmeasured: the numbers in the log are
/// the data, the verdict is a convenience].
pub const MIN_CHANGED_FRAC: f64 = 0.01;
pub const MIN_MEAN_ABS: f64 = 0.5;
pub const NOISE_MULT: f64 = 4.0;
pub const NOISE_MAX_FRAC: f64 = 0.25;

/// A harmless clickable the click step may press: registry name and what the
/// screen reader must say before anything is sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Target {
    pub name: &'static str,
    /// What the screen reader must say before anything is sent.
    pub screen: Context,
    /// For popups: the single button the reader must see.
    pub popup_button: Option<PopupButton>,
}

/// The one target the probe knows: the close X of the measured tutorial
/// popup (`ui` effect in `docs/design/dd-act.md` section 6; D-073). Security
/// review B4 dropped the combat hero portrait: its harmlessness is
/// unverified.
pub const TARGETS: [Target; 1] = [Target {
    name: "popup_dismiss_close",
    screen: Context::Popup,
    popup_button: Some(PopupButton::Close),
}];

/// Looks a target up by name.
pub fn target(name: &str) -> Option<Target> {
    TARGETS.iter().copied().find(|t| t.name == name)
}

/// The verified entry called `name` in a registry list (`None` when the
/// entry is absent or not verified).
pub fn pick_verified(list: Vec<Clickable>, name: &str) -> Option<Clickable> {
    list.into_iter().find(|c| c.name == name && c.verified)
}

/// The verified registry entry of a target (`None` = not verified or gone:
/// then nothing is sent).
pub fn registry_entry(t: &Target) -> Option<Clickable> {
    pick_verified(registry(ScreenContext::Popup), t.name)
}

/// Parsed command line of `dd-advisor bg-probe`.
#[derive(Debug, Clone, PartialEq)]
pub struct Args {
    pub save_dir: PathBuf,
    pub step: ProbeStep,
    pub target: Option<Target>,
    /// Normalized client point of a hover without a target.
    pub at: Option<(f64, f64)>,
    pub note: String,
    pub out_dir: PathBuf,
    pub game_dir: Option<PathBuf>,
    /// How long to wait for the press and the background state.
    pub wait_secs: u64,
}

/// The usage text.
pub const USAGE: &str = "usage: dd-bgprobe --save-dir DIR --step hover|click (--target NAME | --at X,Y) [options]

Diagnostic (Windows only; its own executable, not part of dd-advisor): sends ONE hover (or, after a hover that
visibly worked, ONE click) to the game window as window messages while the
game is NOT in front, then compares window captures (numbers only, no image
is stored). Needs the user's own hardware F10 press for each step, the spare
slot profile_1 (never profile_0), no dd-advisor advise / helper scripts
running at the same time. See docs/design/background-input.md and the
procedure E-BG in docs/phase0-recon.md.

  --save-dir DIR   the spare slot folder (profile_1); only its name and its
                   parent are checked, nothing in it is read
  --step S         hover (one mouse move) or click (move, down, up)
  --target NAME    popup_dismiss_close (registry position; a click needs it);
                   hover may use --at instead
  --at X,Y         hover only: normalized client point, 0..1 each
  --note LABEL     scenario label for the log, e.g. occluded, monitor2, vdesktop
                   (letters, digits, - and _, at most 32)
  --out-dir DIR    log folder (default logs\\bg-probe next to the exe; never
                   inside the save or game folders)
  --game-dir DIR   game install (default $DD_GAME_DIR or Steam detection)
  --wait-secs N    how long to wait for F10 and the background state (default 90, 20..=600)";

/// The default log folder: `logs/bg-probe` next to the executable.
pub fn default_out_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(|d| d.join("logs").join("bg-probe")))
        .unwrap_or_else(|| PathBuf::from("logs").join("bg-probe"))
}

/// Parses the arguments after `bg-probe`.
pub fn parse(
    mut it: impl Iterator<Item = String>,
    default_out_dir: PathBuf,
) -> Result<Args, String> {
    let mut save_dir = None;
    let mut step = None;
    let mut tgt = None;
    let mut at = None;
    let mut note = String::from("unlabelled");
    let mut out_dir = default_out_dir;
    let mut game_dir = None;
    let mut wait_secs = 90u64;
    while let Some(arg) = it.next() {
        let mut val = |name: &str| it.next().ok_or(format!("{name} needs a value"));
        match arg.as_str() {
            "--save-dir" => save_dir = Some(PathBuf::from(val("--save-dir")?)),
            "--step" => {
                step = Some(match val("--step")?.as_str() {
                    "hover" => ProbeStep::Hover,
                    "click" => ProbeStep::Click,
                    _ => return Err("--step wants hover or click".into()),
                })
            }
            "--target" => {
                let n = val("--target")?;
                tgt = Some(target(&n).ok_or(format!(
                    "unknown --target {n:?} (allowed: popup_dismiss_close)"
                ))?);
            }
            "--at" => at = Some(parse_at(&val("--at")?)?),
            "--note" => {
                note = val("--note")?;
                if note.is_empty()
                    || note.len() > 32
                    || !note
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
                {
                    return Err("--note must match [A-Za-z0-9_-]{1,32}".into());
                }
            }
            "--out-dir" => out_dir = PathBuf::from(val("--out-dir")?),
            "--game-dir" => game_dir = Some(PathBuf::from(val("--game-dir")?)),
            "--wait-secs" => {
                wait_secs = val("--wait-secs")?.parse().map_err(|_| "bad --wait-secs")?;
                if !(20..=600).contains(&wait_secs) {
                    return Err("--wait-secs out of range (20..=600)".into());
                }
            }
            "-h" | "--help" => return Err(String::new()),
            other => return Err(format!("unknown argument {other:?}")),
        }
    }
    let save_dir = save_dir.ok_or("--save-dir is required")?;
    let step = step.ok_or("--step is required")?;
    match (step, tgt.is_some(), at.is_some()) {
        (_, true, true) => return Err("give --target or --at, not both".into()),
        (ProbeStep::Click, false, _) => {
            return Err("a click needs --target popup_dismiss_close".into());
        }
        (ProbeStep::Hover, false, false) => return Err("a hover needs --target or --at".into()),
        _ => {}
    }
    Ok(Args {
        save_dir,
        step,
        target: tgt,
        at,
        note,
        out_dir,
        game_dir,
        wait_secs,
    })
}

fn parse_at(s: &str) -> Result<(f64, f64), String> {
    let (x, y) = s.split_once(',').ok_or("--at wants X,Y")?;
    let x: f64 = x.trim().parse().map_err(|_| "bad --at X")?;
    let y: f64 = y.trim().parse().map_err(|_| "bad --at Y")?;
    if !(0.0..=1.0).contains(&x) || !(0.0..=1.0).contains(&y) {
        return Err("--at values must be between 0 and 1".into());
    }
    Ok((x, y))
}

/// Which slot a `--save-dir` names, and whether it is the spare slot.
/// Only the folder NAME and the textual path are examined here.
pub fn spare_slot_ok(save_dir: &std::path::Path) -> bool {
    let name = save_dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    dd_save::folder::ProfileId::from_dir_name(&name) == Some(dd_save::folder::ProfileId(1))
        && !dd_save::folder::points_at_profile_zero(save_dir)
}

/// The probe's normalized point (client fraction) for the plan.
pub fn plan_point(args: &Args) -> Option<(f64, f64)> {
    if let Some(t) = &args.target {
        let c = registry_entry(t)?;
        return Some((
            f64::from(c.cx) / f64::from(CLIENT.0),
            f64::from(c.cy) / f64::from(CLIENT.1),
        ));
    }
    args.at
}

/// A normalized point as client pixels (clamped inside the client).
pub fn client_point(norm: (f64, f64), client: (i32, i32)) -> (i32, i32) {
    let px = |n: f64, size: i32| ((n * f64::from(size)).floor() as i32).clamp(0, size - 1);
    (px(norm.0, client.0), px(norm.1, client.1))
}

/// A pixel rectangle `[x0, x1) x [y0, y1)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PxRect {
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
}

/// The compared region around a client point, clipped to the client.
pub fn region_around(point: (i32, i32), client: (i32, i32)) -> PxRect {
    let hx = (REGION_HALF.0 * f64::from(client.0)).round() as i32;
    let hy = (REGION_HALF.1 * f64::from(client.1)).round() as i32;
    PxRect {
        x0: (point.0 - hx).max(0),
        y0: (point.1 - hy).max(0),
        x1: (point.0 + hx).min(client.0),
        y1: (point.1 + hy).min(client.1),
    }
}

/// Numbers describing how two captures differ in an area.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Diff {
    /// Mean absolute difference over the three colour channels (0..=255).
    pub mean_abs: f64,
    /// Fraction of pixels with any channel difference above
    /// [`CHANGED_PIXEL_DELTA`].
    pub changed_frac: f64,
    /// Largest single-channel difference.
    pub max_abs: u8,
    /// Pixels compared.
    pub pixels: u64,
}

/// Compares two BGRA frames of `width x height` in the area `inside` (the
/// rectangle) or, with `outside` true, everywhere EXCEPT the rectangle.
/// `None` when a frame has the wrong length or nothing is compared.
pub fn diff_frames(
    a: &[u8],
    b: &[u8],
    width: i32,
    height: i32,
    rect: PxRect,
    outside: bool,
) -> Option<Diff> {
    if width <= 0 || height <= 0 {
        return None;
    }
    let n = (width as usize) * (height as usize) * 4;
    if a.len() != n || b.len() != n {
        return None;
    }
    let (mut sum, mut changed, mut max, mut count) = (0u64, 0u64, 0u8, 0u64);
    for y in 0..height {
        for x in 0..width {
            let inside = x >= rect.x0 && x < rect.x1 && y >= rect.y0 && y < rect.y1;
            if inside == outside {
                continue;
            }
            let i = ((y as usize) * (width as usize) + (x as usize)) * 4;
            let mut px_max = 0u8;
            for c in 0..3 {
                let d = a[i + c].abs_diff(b[i + c]);
                sum += u64::from(d);
                px_max = px_max.max(d);
            }
            max = max.max(px_max);
            if px_max > CHANGED_PIXEL_DELTA {
                changed += 1;
            }
            count += 1;
        }
    }
    (count > 0).then(|| Diff {
        mean_abs: sum as f64 / (count as f64 * 3.0),
        changed_frac: changed as f64 / count as f64,
        max_abs: max,
        pixels: count,
    })
}

/// What the numbers say.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// The region changed clearly more than the noise floor, and more than
    /// the rest of the frame.
    LikelyReacted,
    /// Nothing beyond the noise floor in the region.
    NoVisibleReaction,
    /// Too noisy, or the whole frame changed alike: cannot tell.
    Inconclusive,
}

impl Verdict {
    pub fn name(self) -> &'static str {
        match self {
            Verdict::LikelyReacted => "likely_reacted",
            Verdict::NoVisibleReaction => "no_visible_reaction",
            Verdict::Inconclusive => "inconclusive",
        }
    }
}

/// The four measurements of one run.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Metrics {
    /// Region: first "before" capture against the second one.
    pub region_noise: Diff,
    /// Region: second "before" capture against the "after" capture.
    pub region_after: Diff,
    /// Outside the region: the same two comparisons.
    pub outside_noise: Diff,
    pub outside_after: Diff,
}

/// Turns the numbers into a verdict and a reason word.
pub fn verdict(m: &Metrics) -> (Verdict, &'static str) {
    if m.region_noise.changed_frac > NOISE_MAX_FRAC || m.outside_noise.changed_frac > NOISE_MAX_FRAC
    {
        return (Verdict::Inconclusive, "noisy_before_frames");
    }
    let need_frac = MIN_CHANGED_FRAC.max(NOISE_MULT * m.region_noise.changed_frac);
    let need_mean = MIN_MEAN_ABS.max(NOISE_MULT * m.region_noise.mean_abs);
    let reacted = m.region_after.changed_frac >= need_frac && m.region_after.mean_abs >= need_mean;
    if !reacted {
        return (Verdict::NoVisibleReaction, "region_within_noise");
    }
    if m.outside_after.changed_frac >= m.region_after.changed_frac {
        return (Verdict::Inconclusive, "whole_frame_changed");
    }
    (Verdict::LikelyReacted, "region_changed_more_than_noise")
}

/// A click also counts as reacted when the screen reader's context changed
/// (for example the popup is gone) even if the pixel numbers are global.
pub fn click_verdict(
    base: (Verdict, &'static str),
    before: Context,
    after: Context,
) -> (Verdict, &'static str) {
    if base.0 != Verdict::LikelyReacted && before != after {
        return (Verdict::LikelyReacted, "screen_context_changed");
    }
    base
}

/// What the read-only look at the real cursor returned. Only a successful
/// reading that is away from the game lets a message go out; the failure
/// case counts as "over the game" (fail closed, review B3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CursorRead {
    /// The position could not be read (or the window is gone).
    Unreadable,
    /// The position was read.
    At {
        /// Inside the game's client rectangle.
        in_client: bool,
        /// The window under the cursor belongs to the game's process.
        over_game_process: bool,
    },
}

impl CursorRead {
    /// A reading with the cursor away from the game.
    pub const AWAY: CursorRead = CursorRead::At {
        in_client: false,
        over_game_process: false,
    };

    /// Whether the cursor counts as over the game.
    pub fn over_game(self) -> bool {
        match self {
            CursorRead::Unreadable => true,
            CursorRead::At {
                in_client,
                over_game_process,
            } => in_client || over_game_process,
        }
    }
}

/// Reasons the probe refuses to send (empty = go).
#[derive(Debug, Clone, PartialEq)]
pub struct Facts {
    pub now_ms: u128,
    pub spare_slot: bool,
    pub slot_root_detected: bool,
    pub other_slots_quiet: bool,
    pub stop_file: bool,
    /// Another F10 listener (a running advisor or a second probe) exists.
    pub other_listener: bool,
    pub per_monitor_dpi_aware: bool,
    pub dpi: u32,
    pub client: (i32, i32),
    pub visible: bool,
    pub minimized: bool,
    /// The system reports a foreground window at all.
    pub foreground_known: bool,
    pub foreground_is_game: bool,
    pub identity_ok: bool,
    pub image_ok: bool,
    pub capture_ok: bool,
    /// Where the real cursor is (unreadable counts as over the game).
    pub cursor: CursorRead,
    /// The screen reader's context on the "before" capture.
    pub screen: Option<Context>,
    pub popup_button: Option<PopupButton>,
    /// The same reading taken at the F10 press, while the game was in front.
    pub screen_at_press: Option<Context>,
    pub popup_button_at_press: Option<PopupButton>,
    pub prior_hover_ok: bool,
}

/// Every failed precondition by name (empty = all hold). Pure; nothing here
/// sends anything.
pub fn blockers(step: ProbeStep, target: Option<&Target>, f: &Facts) -> Vec<&'static str> {
    let mut out = Vec::new();
    let mut need = |ok: bool, name: &'static str| {
        if !ok {
            out.push(name);
        }
    };
    need(f.now_ms < BG_PROBE_EXPIRES_MS, "expired");
    need(f.spare_slot, "not_spare_slot");
    need(f.slot_root_detected, "save_folder_not_detected");
    need(f.other_slots_quiet, "other_slots_not_quiet");
    need(!f.stop_file, "stop_file");
    need(!f.other_listener, "other_f10_listener");
    need(f.per_monitor_dpi_aware, "tool_dpi_unaware");
    need(f.dpi == DPI_100, "display_scaling_not_100");
    need(f.client == CLIENT, "client_not_1280x720");
    need(f.visible, "window_hidden");
    need(!f.minimized, "window_minimized");
    need(f.foreground_known, "foreground_unknown");
    need(!f.foreground_is_game, "game_in_front");
    need(f.identity_ok, "process_identity");
    need(f.image_ok, "image_mismatch");
    need(f.capture_ok, "capture_failed");
    need(!f.cursor.over_game(), "cursor_over_game");
    // What the user saw when pressing F10 (game in front) must be what is
    // there when the probe sends (game behind).
    need(
        f.screen_at_press.is_some()
            && f.screen_at_press == f.screen
            && f.popup_button_at_press == f.popup_button,
        "screen_changed_since_press",
    );
    if let Some(t) = target {
        need(
            f.screen == Some(t.screen) && f.popup_button == t.popup_button,
            "screen_mismatch",
        );
    }
    if step == ProbeStep::Click {
        need(f.prior_hover_ok, "no_prior_hover_reaction");
    }
    out
}

/// What the witness sees right before one message.
#[derive(Debug, Clone, PartialEq)]
pub struct WitnessFacts {
    pub stop_file: bool,
    pub stop_chord: bool,
    pub hook_alive: bool,
    pub hwnd_matches: bool,
    pub geometry_present: bool,
    pub identity_ok: bool,
    pub image_ok: bool,
    pub visible: bool,
    pub minimized: bool,
    pub client: (i32, i32),
    pub dpi: u32,
    pub foreground_known: bool,
    pub foreground_is_game: bool,
    /// Where the real cursor is (unreadable counts as over the game).
    pub cursor: CursorRead,
}

/// The decision made before every Move and Down (review A2: pure, so it is
/// tested on every OS).
pub fn witness_decision(f: &WitnessFacts) -> Result<(), Refusal> {
    if f.stop_file || f.stop_chord {
        return Err(Refusal::StopRequested);
    }
    // The stop chord is only heard through the hook: a dead hook = stop.
    if !f.hook_alive {
        return Err(Refusal::Other("stop_hook_not_running"));
    }
    if !f.hwnd_matches || !f.geometry_present || !f.identity_ok || !f.image_ok {
        return Err(Refusal::WindowChanged);
    }
    if !f.visible || f.minimized {
        return Err(Refusal::WindowNotReady);
    }
    // Review A1: the mapping the point was made for must still hold.
    if f.client != CLIENT || f.dpi != DPI_100 {
        return Err(Refusal::Other("client_or_scaling_changed"));
    }
    // Review A8: no foreground window at all (a window switch in progress)
    // is not "the game is behind".
    if !f.foreground_known {
        return Err(Refusal::Other("foreground_unknown"));
    }
    if f.foreground_is_game {
        return Err(Refusal::GameInFront);
    }
    if f.cursor.over_game() {
        return Err(Refusal::CursorOverGame);
    }
    Ok(())
}

/// A window class name that is safe to log: 1..=64 of `[A-Za-z0-9_]`, else a
/// fixed word (review A8: nothing from the target is logged unfiltered).
pub fn sanitize_class(raw: Option<&str>) -> String {
    match raw {
        None => "unread".to_owned(),
        Some(c)
            if (1..=64).contains(&c.len())
                && c.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') =>
        {
            c.to_owned()
        }
        Some(_) => "unsafe_name".to_owned(),
    }
}

/// Whether the point (client px) lies in the compared region.
pub fn point_in_region(p: (i32, i32), r: PxRect) -> bool {
    p.0 >= r.x0 && p.0 < r.x1 && p.1 >= r.y0 && p.1 < r.y1
}

/// SHA-256 as lower-case hex (the probe logs the hash of its own
/// executable, so a log line can be matched to a CI-built binary; written
/// here to avoid a new dependency).
pub fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let mut msg = data.to_vec();
    let bit_len = (data.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in msg.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for (i, b) in chunk.as_chunks::<4>().0.iter().enumerate() {
            w[i] = u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ (!e & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (x, y) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *x = x.wrapping_add(y);
        }
    }
    h.iter().map(|x| format!("{x:08x}")).collect()
}

/// Value of `"key":<digits>` in a log line.
fn field_u128(line: &str, key: &str) -> Option<u128> {
    let pat = format!("\"{key}\":");
    let rest = &line[line.find(&pat)? + pat.len()..];
    let end = rest
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(rest.len());
    rest[..end].parse().ok()
}

/// Whether the log text holds a hover record of THIS game process, on the
/// SAME target the click will use, whose verdict was `likely_reacted`, sent
/// with the real cursor NOT over the game, at most
/// [`PRIOR_HOVER_MAX_AGE_MS`] old. Agents never write this log (design
/// section 7); a hand-edited log is outside what the code can detect.
pub fn prior_hover_ok(log: &str, pid: u32, start_ms: u64, target: &str, now_ms: u128) -> bool {
    let want_target = format!("\"target\":\"{target}\"");
    log.lines().any(|l| {
        l.contains("\"step\":\"hover\"")
            && l.contains(&want_target)
            && l.contains("\"verdict\":\"likely_reacted\"")
            && l.contains("\"sent\":true")
            && l.contains("\"cursor_over_game\":false")
            && field_u128(l, "pid") == Some(u128::from(pid))
            && field_u128(l, "start_ms") == Some(u128::from(start_ms))
            && field_u128(l, "ts_ms")
                .is_some_and(|t| t <= now_ms && now_ms - t <= PRIOR_HOVER_MAX_AGE_MS)
    })
}

/// A tiny JSON object builder (the log lines are hand-written; the tests
/// parse them with `serde_json`).
#[derive(Debug, Default)]
pub struct JsonLine {
    parts: Vec<String>,
}

fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for ch in s.chars() {
        match ch {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

impl JsonLine {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn str(&mut self, k: &str, v: &str) -> &mut Self {
        self.parts.push(format!("{}:{}", esc(k), esc(v)));
        self
    }
    pub fn int(&mut self, k: &str, v: impl Into<i128>) -> &mut Self {
        self.parts.push(format!("{}:{}", esc(k), v.into()));
        self
    }
    pub fn uint(&mut self, k: &str, v: u128) -> &mut Self {
        self.parts.push(format!("{}:{}", esc(k), v));
        self
    }
    pub fn num(&mut self, k: &str, v: f64) -> &mut Self {
        let v = if v.is_finite() { v } else { 0.0 };
        self.parts.push(format!("{}:{:.6}", esc(k), v));
        self
    }
    pub fn bool(&mut self, k: &str, v: bool) -> &mut Self {
        self.parts.push(format!("{}:{}", esc(k), v));
        self
    }
    pub fn raw(&mut self, k: &str, json: &str) -> &mut Self {
        self.parts.push(format!("{}:{}", esc(k), json));
        self
    }
    pub fn diff(&mut self, k: &str, d: &Diff) -> &mut Self {
        let mut j = JsonLine::new();
        j.num("mean_abs", d.mean_abs)
            .num("changed_frac", d.changed_frac)
            .int("max_abs", d.max_abs)
            .int("pixels", d.pixels);
        let s = j.build();
        self.raw(k, &s)
    }
    pub fn build(&self) -> String {
        format!("{{{}}}", self.parts.join(","))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(v: &[&str]) -> Result<Args, String> {
        parse(v.iter().map(|s| s.to_string()), PathBuf::from("logs/bg"))
    }

    fn facts_ok() -> Facts {
        Facts {
            now_ms: BG_PROBE_EXPIRES_MS - 1000,
            spare_slot: true,
            slot_root_detected: true,
            other_slots_quiet: true,
            stop_file: false,
            other_listener: false,
            per_monitor_dpi_aware: true,
            dpi: 96,
            client: (1280, 720),
            visible: true,
            minimized: false,
            foreground_known: true,
            foreground_is_game: false,
            identity_ok: true,
            image_ok: true,
            capture_ok: true,
            cursor: CursorRead::AWAY,
            screen: Some(Context::Popup),
            popup_button: Some(PopupButton::Close),
            screen_at_press: Some(Context::Popup),
            popup_button_at_press: Some(PopupButton::Close),
            prior_hover_ok: true,
        }
    }

    #[test]
    fn arguments_need_a_step_a_slot_and_a_point_source() {
        assert!(args(&[]).is_err());
        assert!(args(&["--save-dir", "X", "--step", "hover"]).is_err());
        let a = args(&["--save-dir", "X", "--step", "hover", "--at", "0.5,0.25"]).unwrap();
        assert_eq!(a.at, Some((0.5, 0.25)));
        assert_eq!(a.step, ProbeStep::Hover);
        let a = args(&[
            "--save-dir",
            "X",
            "--step",
            "click",
            "--target",
            "popup_dismiss_close",
        ])
        .unwrap();
        assert_eq!(a.target.map(|t| t.name), Some("popup_dismiss_close"));
        assert_eq!(a.note, "unlabelled");
    }

    #[test]
    fn a_click_needs_a_known_target_and_never_a_free_point() {
        assert!(args(&["--save-dir", "X", "--step", "click", "--at", "0.5,0.5"]).is_err());
        assert!(args(&["--save-dir", "X", "--step", "click"]).is_err());
        assert!(
            args(&["--save-dir", "X", "--step", "click", "--target", "embark"]).is_err(),
            "only the allow-listed targets"
        );
        assert!(
            args(&[
                "--save-dir",
                "X",
                "--step",
                "hover",
                "--target",
                "popup_dismiss_close",
                "--at",
                "0.5,0.5"
            ])
            .is_err()
        );
    }

    #[test]
    fn bad_values_are_refused() {
        for bad in [
            &["--save-dir", "X", "--step", "drag", "--at", "0.5,0.5"][..],
            &["--save-dir", "X", "--step", "hover", "--at", "1.5,0.5"][..],
            &["--save-dir", "X", "--step", "hover", "--at", "0.5"][..],
            &["--save-dir", "X", "--step", "hover", "--at", "a,b"][..],
            &[
                "--save-dir",
                "X",
                "--step",
                "hover",
                "--at",
                "0.5,0.5",
                "--note",
                "a b",
            ][..],
            &[
                "--save-dir",
                "X",
                "--step",
                "hover",
                "--at",
                "0.5,0.5",
                "--wait-secs",
                "5",
            ][..],
            &[
                "--save-dir",
                "X",
                "--step",
                "hover",
                "--at",
                "0.5,0.5",
                "--nope",
            ][..],
        ] {
            assert!(args(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn only_profile_1_is_a_spare_slot() {
        let p = |s: &str| spare_slot_ok(std::path::Path::new(s));
        assert!(p("C:/steam/userdata/1/262060/remote/profile_1"));
        assert!(!p("C:/steam/userdata/1/262060/remote/profile_0"));
        assert!(!p("C:/steam/userdata/1/262060/remote/profile_2"));
        assert!(!p("C:/steam/userdata/1/262060/remote/profile_0/profile_1"));
        assert!(!p("C:/steam/userdata/1/262060/remote"));
        assert!(!p("C:/profile_0/../x/profile_1"));
        assert!(!p("profile_01"));
        assert!(!p(""));
    }

    #[test]
    fn the_allowed_targets_are_verified_registry_entries_on_their_screens() {
        for t in TARGETS {
            let c = registry_entry(&t).unwrap_or_else(|| panic!("{} not verified", t.name));
            assert!(c.cx > 0.0 && c.cx < 1280.0 && c.cy > 0.0 && c.cy < 720.0);
        }
        // The popup close X of D-073.
        let c = registry_entry(&TARGETS[0]).unwrap();
        assert_eq!((c.cx, c.cy), (1007.0, 115.0));
        assert!(
            target("popup_dismiss_continue").is_none(),
            "shares Embark's pixel"
        );
        assert!(target("retreat").is_none());
        assert!(target("hero_1").is_none(), "review B4: popup close only");
        assert_eq!(TARGETS.len(), 1);
    }

    #[test]
    fn only_verified_registry_entries_are_picked() {
        let c = |name: &'static str, verified: bool| Clickable {
            id: dd_ui::AnchorId::PopupClose,
            context: ScreenContext::Popup,
            cx: 10.0,
            cy: 10.0,
            w: 4.0,
            h: 4.0,
            verified,
            name,
        };
        assert!(pick_verified(vec![c("a", false)], "a").is_none());
        assert!(pick_verified(vec![c("a", true)], "b").is_none());
        assert_eq!(
            pick_verified(vec![c("a", false), c("a", true)], "a").map(|k| k.verified),
            Some(true)
        );
        assert!(pick_verified(vec![], "a").is_none());
    }

    #[test]
    fn points_map_inside_the_client_and_regions_are_clipped() {
        assert_eq!(client_point((0.5, 0.5), CLIENT), (640, 360));
        assert_eq!(client_point((0.0, 0.0), CLIENT), (0, 0));
        assert_eq!(client_point((1.0, 1.0), CLIENT), (1279, 719));
        let r = region_around((1007, 115), CLIENT);
        assert_eq!((r.x0, r.x1), (1007 - 77, 1007 + 77));
        assert_eq!((r.y0, r.y1), (115 - 65, 115 + 65));
        let r = region_around((0, 0), CLIENT);
        assert_eq!((r.x0, r.y0), (0, 0));
        let r = region_around((1279, 719), CLIENT);
        assert_eq!((r.x1, r.y1), (1280, 720));
    }

    fn frame(w: i32, h: i32, v: u8) -> Vec<u8> {
        vec![v; (w * h * 4) as usize]
    }

    #[test]
    fn identical_frames_have_zero_difference_inside_and_outside() {
        let a = frame(40, 20, 9);
        let r = PxRect {
            x0: 10,
            y0: 5,
            x1: 20,
            y1: 10,
        };
        for outside in [false, true] {
            let d = diff_frames(&a, &a, 40, 20, r, outside).unwrap();
            assert_eq!((d.mean_abs, d.changed_frac, d.max_abs), (0.0, 0.0, 0));
        }
    }

    #[test]
    fn a_change_inside_the_region_shows_inside_only() {
        let a = frame(40, 20, 0);
        let mut b = a.clone();
        let r = PxRect {
            x0: 10,
            y0: 5,
            x1: 20,
            y1: 10,
        };
        for y in 5..10 {
            for x in 10..20 {
                let i = ((y * 40 + x) * 4) as usize;
                b[i..i + 3].copy_from_slice(&[100, 100, 100]);
            }
        }
        let inn = diff_frames(&a, &b, 40, 20, r, false).unwrap();
        let out = diff_frames(&a, &b, 40, 20, r, true).unwrap();
        assert_eq!(inn.pixels, 50);
        assert_eq!(inn.changed_frac, 1.0);
        assert_eq!(inn.max_abs, 100);
        assert_eq!(inn.mean_abs, 100.0);
        assert_eq!(out.pixels, 40 * 20 - 50);
        assert_eq!(out.changed_frac, 0.0);
    }

    #[test]
    fn small_differences_do_not_count_as_changed_pixels() {
        let a = frame(10, 10, 100);
        let b = frame(10, 10, 100 + CHANGED_PIXEL_DELTA);
        let r = PxRect {
            x0: 0,
            y0: 0,
            x1: 10,
            y1: 10,
        };
        let d = diff_frames(&a, &b, 10, 10, r, false).unwrap();
        assert_eq!(d.changed_frac, 0.0);
        assert!(d.mean_abs > 0.0);
    }

    #[test]
    fn mismatched_frames_give_no_numbers() {
        let a = frame(10, 10, 0);
        let r = PxRect {
            x0: 0,
            y0: 0,
            x1: 5,
            y1: 5,
        };
        assert!(diff_frames(&a, &frame(10, 9, 0), 10, 10, r, false).is_none());
        assert!(diff_frames(&a, &a, 0, 10, r, false).is_none());
        let empty = PxRect {
            x0: 3,
            y0: 3,
            x1: 3,
            y1: 3,
        };
        assert!(diff_frames(&a, &a, 10, 10, empty, false).is_none());
    }

    fn d(mean: f64, frac: f64) -> Diff {
        Diff {
            mean_abs: mean,
            changed_frac: frac,
            max_abs: 0,
            pixels: 100,
        }
    }

    #[test]
    fn verdicts_follow_noise_and_locality() {
        let still = d(0.0, 0.0);
        // Quiet game, region changes, outside does not.
        let m = Metrics {
            region_noise: still,
            region_after: d(8.0, 0.2),
            outside_noise: still,
            outside_after: d(0.0, 0.0),
        };
        assert_eq!(verdict(&m).0, Verdict::LikelyReacted);
        // Nothing changes.
        let m = Metrics {
            region_after: still,
            ..m
        };
        assert_eq!(verdict(&m).0, Verdict::NoVisibleReaction);
        // A change as small as the noise is no reaction.
        let m = Metrics {
            region_noise: d(2.0, 0.05),
            region_after: d(2.5, 0.06),
            outside_noise: still,
            outside_after: still,
        };
        assert_eq!(verdict(&m).0, Verdict::NoVisibleReaction);
        // The whole frame changes alike: not a hover effect.
        let m = Metrics {
            region_noise: still,
            region_after: d(8.0, 0.2),
            outside_noise: still,
            outside_after: d(8.0, 0.3),
        };
        assert_eq!(verdict(&m), (Verdict::Inconclusive, "whole_frame_changed"));
        // A very noisy game cannot be judged.
        let m = Metrics {
            region_noise: d(30.0, 0.6),
            region_after: d(40.0, 0.9),
            outside_noise: still,
            outside_after: still,
        };
        assert_eq!(verdict(&m), (Verdict::Inconclusive, "noisy_before_frames"));
    }

    #[test]
    fn a_click_that_changes_the_screen_counts_even_with_global_pixel_change() {
        let global = (Verdict::Inconclusive, "whole_frame_changed");
        assert_eq!(
            click_verdict(global, Context::Popup, Context::DungeonExplore),
            (Verdict::LikelyReacted, "screen_context_changed")
        );
        assert_eq!(
            click_verdict(global, Context::Popup, Context::Popup),
            global
        );
    }

    #[test]
    fn a_ready_world_has_no_blockers_for_a_hover_and_a_click() {
        let t = TARGETS[0];
        assert!(blockers(ProbeStep::Hover, Some(&t), &facts_ok()).is_empty());
        assert!(blockers(ProbeStep::Click, Some(&t), &facts_ok()).is_empty());
        assert!(blockers(ProbeStep::Hover, None, &facts_ok()).is_empty());
    }

    #[test]
    fn each_failed_precondition_is_a_named_blocker() {
        let t = TARGETS[0];
        type Mut = Box<dyn Fn(&mut Facts)>;
        let cases: Vec<(&str, Mut)> = vec![
            ("expired", Box::new(|f| f.now_ms = BG_PROBE_EXPIRES_MS)),
            ("not_spare_slot", Box::new(|f| f.spare_slot = false)),
            (
                "save_folder_not_detected",
                Box::new(|f| f.slot_root_detected = false),
            ),
            (
                "other_slots_not_quiet",
                Box::new(|f| f.other_slots_quiet = false),
            ),
            ("stop_file", Box::new(|f| f.stop_file = true)),
            ("other_f10_listener", Box::new(|f| f.other_listener = true)),
            (
                "foreground_unknown",
                Box::new(|f| f.foreground_known = false),
            ),
            (
                "cursor_over_game",
                Box::new(|f| f.cursor = CursorRead::Unreadable),
            ),
            (
                "screen_changed_since_press",
                Box::new(|f| f.screen_at_press = Some(Context::Combat)),
            ),
            (
                "screen_changed_since_press",
                Box::new(|f| f.screen_at_press = None),
            ),
            (
                "screen_changed_since_press",
                Box::new(|f| f.popup_button_at_press = None),
            ),
            (
                "tool_dpi_unaware",
                Box::new(|f| f.per_monitor_dpi_aware = false),
            ),
            ("display_scaling_not_100", Box::new(|f| f.dpi = 120)),
            ("client_not_1280x720", Box::new(|f| f.client = (1920, 1080))),
            ("window_hidden", Box::new(|f| f.visible = false)),
            ("window_minimized", Box::new(|f| f.minimized = true)),
            ("game_in_front", Box::new(|f| f.foreground_is_game = true)),
            ("process_identity", Box::new(|f| f.identity_ok = false)),
            ("image_mismatch", Box::new(|f| f.image_ok = false)),
            ("capture_failed", Box::new(|f| f.capture_ok = false)),
            (
                "screen_mismatch",
                Box::new(|f| f.screen = Some(Context::Combat)),
            ),
            ("screen_mismatch", Box::new(|f| f.screen = None)),
            (
                "screen_mismatch",
                Box::new(|f| f.popup_button = Some(PopupButton::BottomCentre)),
            ),
            (
                "no_prior_hover_reaction",
                Box::new(|f| f.prior_hover_ok = false),
            ),
        ];
        for (name, m) in cases {
            let mut f = facts_ok();
            m(&mut f);
            let b = blockers(ProbeStep::Click, Some(&t), &f);
            assert!(b.contains(&name), "{name} missing from {b:?}");
        }
        // A hover needs no prior hover and, without a target, no screen
        // (the press-time reading must still equal the later one).
        let mut f = facts_ok();
        f.prior_hover_ok = false;
        f.screen = Some(Context::Combat);
        f.screen_at_press = Some(Context::Combat);
        f.popup_button = None;
        f.popup_button_at_press = None;
        assert!(blockers(ProbeStep::Hover, None, &f).is_empty());
        // A hover WITH a target checks the screen too (review A9, L16).
        assert!(blockers(ProbeStep::Hover, Some(&t), &f).contains(&"screen_mismatch"));
        let mut f = facts_ok();
        f.screen = Some(Context::DungeonExplore);
        f.screen_at_press = Some(Context::DungeonExplore);
        let b = blockers(ProbeStep::Hover, Some(&t), &f);
        assert_eq!(b, vec!["screen_mismatch"]);
    }

    #[test]
    fn a_click_needs_a_recent_hover_of_this_process_and_target_that_reacted() {
        struct L {
            ts: u128,
            pid: u32,
            start: u64,
            verdict: &'static str,
            step: &'static str,
            sent: bool,
            target: &'static str,
            cursor_over: bool,
        }
        let base = |ts| L {
            ts,
            pid: 7,
            start: 55,
            verdict: "likely_reacted",
            step: "hover",
            sent: true,
            target: "popup_dismiss_close",
            cursor_over: false,
        };
        let line = |l: &L| {
            let mut j = JsonLine::new();
            j.uint("ts_ms", l.ts)
                .str("step", l.step)
                .str("target", l.target)
                .int("pid", l.pid)
                .int("start_ms", l.start)
                .bool("sent", l.sent)
                .bool("cursor_over_game", l.cursor_over)
                .str("verdict", l.verdict);
            j.build()
        };
        let now = 200_000_000u128;
        let t = "popup_dismiss_close";
        let ok = line(&base(now - 1000));
        assert!(prior_hover_ok(&ok, 7, 55, t, now));
        assert!(!prior_hover_ok(&ok, 8, 55, t, now), "other pid");
        assert!(!prior_hover_ok(&ok, 7, 56, t, now), "other start time");
        assert!(!prior_hover_ok(&ok, 7, 55, "-", now), "other target");
        assert!(!prior_hover_ok("", 7, 55, t, now));
        let bad = [
            L {
                verdict: "no_visible_reaction",
                ..base(now - 1000)
            },
            L {
                verdict: "inconclusive",
                ..base(now - 1000)
            },
            L {
                step: "click",
                ..base(now - 1000)
            },
            L {
                sent: false,
                ..base(now - 1000)
            },
            L {
                target: "-",
                ..base(now - 1000)
            },
            L {
                cursor_over: true,
                ..base(now - 1000)
            },
            base(now + 5),
            base(now - PRIOR_HOVER_MAX_AGE_MS - 1),
        ];
        for b in &bad {
            let l = line(b);
            assert!(!prior_hover_ok(&l, 7, 55, t, now), "{l}");
        }
        // The age limit is inclusive at the boundary.
        let edge = line(&base(now - PRIOR_HOVER_MAX_AGE_MS));
        assert!(prior_hover_ok(&edge, 7, 55, t, now));
        // pid 7 must not match pid 77.
        let other = line(&L {
            pid: 77,
            ..base(now - 1000)
        });
        assert!(!prior_hover_ok(&other, 7, 55, t, now));
    }

    #[test]
    fn the_verdict_thresholds_are_inclusive() {
        // Review A9 (L19): exactly at the needed change is a reaction.
        let still = d(0.0, 0.0);
        let m = Metrics {
            region_noise: still,
            region_after: d(MIN_MEAN_ABS, MIN_CHANGED_FRAC),
            outside_noise: still,
            outside_after: still,
        };
        assert_eq!(verdict(&m).0, Verdict::LikelyReacted);
        let below = Metrics {
            region_after: d(MIN_MEAN_ABS, MIN_CHANGED_FRAC * 0.99),
            ..m
        };
        assert_eq!(verdict(&below).0, Verdict::NoVisibleReaction);
        let below_mean = Metrics {
            region_after: d(MIN_MEAN_ABS * 0.99, MIN_CHANGED_FRAC),
            ..m
        };
        assert_eq!(verdict(&below_mean).0, Verdict::NoVisibleReaction);
        // The noise limit itself is still judged, just above it is not.
        let noisy_edge = Metrics {
            region_noise: d(0.0, NOISE_MAX_FRAC),
            region_after: d(50.0, 1.0),
            outside_noise: still,
            outside_after: still,
        };
        assert_eq!(verdict(&noisy_edge).0, Verdict::LikelyReacted);
        let noisy = Metrics {
            region_noise: d(0.0, NOISE_MAX_FRAC + 0.01),
            ..noisy_edge
        };
        assert_eq!(verdict(&noisy).0, Verdict::Inconclusive);
        // Locality: equal change outside is "whole frame"; less is fine.
        let eq = Metrics {
            outside_after: d(50.0, 1.0),
            ..noisy_edge
        };
        assert_eq!(verdict(&eq).0, Verdict::Inconclusive);
    }

    fn wf() -> WitnessFacts {
        WitnessFacts {
            stop_file: false,
            stop_chord: false,
            hook_alive: true,
            hwnd_matches: true,
            geometry_present: true,
            identity_ok: true,
            image_ok: true,
            visible: true,
            minimized: false,
            client: CLIENT,
            dpi: DPI_100,
            foreground_known: true,
            foreground_is_game: false,
            cursor: CursorRead::AWAY,
        }
    }

    #[test]
    fn the_witness_allows_only_the_exact_ready_state_and_names_each_refusal() {
        assert_eq!(witness_decision(&wf()), Ok(()));
        type Mut = Box<dyn Fn(&mut WitnessFacts)>;
        let cases: Vec<(Refusal, Mut)> = vec![
            (Refusal::StopRequested, Box::new(|f| f.stop_file = true)),
            (Refusal::StopRequested, Box::new(|f| f.stop_chord = true)),
            (
                Refusal::Other("stop_hook_not_running"),
                Box::new(|f| f.hook_alive = false),
            ),
            (Refusal::WindowChanged, Box::new(|f| f.hwnd_matches = false)),
            (
                Refusal::WindowChanged,
                Box::new(|f| f.geometry_present = false),
            ),
            (Refusal::WindowChanged, Box::new(|f| f.identity_ok = false)),
            (Refusal::WindowChanged, Box::new(|f| f.image_ok = false)),
            (Refusal::WindowNotReady, Box::new(|f| f.visible = false)),
            (Refusal::WindowNotReady, Box::new(|f| f.minimized = true)),
            (
                Refusal::Other("client_or_scaling_changed"),
                Box::new(|f| f.client = (1920, 1080)),
            ),
            (
                Refusal::Other("client_or_scaling_changed"),
                Box::new(|f| f.dpi = 144),
            ),
            (
                Refusal::Other("foreground_unknown"),
                Box::new(|f| f.foreground_known = false),
            ),
            (
                Refusal::GameInFront,
                Box::new(|f| f.foreground_is_game = true),
            ),
            (
                Refusal::CursorOverGame,
                Box::new(|f| f.cursor = CursorRead::Unreadable),
            ),
            (
                Refusal::CursorOverGame,
                Box::new(|f| {
                    f.cursor = CursorRead::At {
                        in_client: true,
                        over_game_process: false,
                    }
                }),
            ),
            (
                Refusal::CursorOverGame,
                Box::new(|f| {
                    f.cursor = CursorRead::At {
                        in_client: false,
                        over_game_process: true,
                    }
                }),
            ),
        ];
        for (want, m) in cases {
            let mut f = wf();
            m(&mut f);
            assert_eq!(witness_decision(&f), Err(want), "{f:?}");
        }
        // A stop beats every other reason.
        let mut f = wf();
        f.stop_file = true;
        f.foreground_is_game = true;
        assert_eq!(witness_decision(&f), Err(Refusal::StopRequested));
    }

    #[test]
    fn an_unreadable_cursor_counts_as_over_the_game() {
        // Review L38: the fail-closed polarity lives in pure code.
        assert!(CursorRead::Unreadable.over_game());
        assert!(!CursorRead::AWAY.over_game());
        for (a, b) in [(true, false), (false, true), (true, true)] {
            assert!(
                CursorRead::At {
                    in_client: a,
                    over_game_process: b
                }
                .over_game()
            );
        }
        // Both the click gate and the per-message witness block on it.
        let mut f = facts_ok();
        f.cursor = CursorRead::Unreadable;
        assert!(blockers(ProbeStep::Hover, None, &f).contains(&"cursor_over_game"));
        let mut w = wf();
        w.cursor = CursorRead::Unreadable;
        assert_eq!(witness_decision(&w), Err(Refusal::CursorOverGame));
    }

    #[test]
    fn two_unread_screens_do_not_count_as_unchanged() {
        // Review L20: None == None must not pass as "same screen".
        let mut f = facts_ok();
        f.screen = None;
        f.screen_at_press = None;
        f.popup_button = None;
        f.popup_button_at_press = None;
        assert!(blockers(ProbeStep::Hover, None, &f).contains(&"screen_changed_since_press"));
        // Read at the press, unreadable now: also blocked.
        let mut f = facts_ok();
        f.screen = None;
        assert!(blockers(ProbeStep::Hover, None, &f).contains(&"screen_changed_since_press"));
    }

    #[test]
    fn class_names_are_logged_only_when_plain() {
        assert_eq!(sanitize_class(None), "unread");
        assert_eq!(sanitize_class(Some("SDL_app")), "SDL_app");
        assert_eq!(sanitize_class(Some("a".repeat(64).as_str())).len(), 64);
        assert_eq!(sanitize_class(Some("a".repeat(65).as_str())), "unsafe_name");
        assert_eq!(sanitize_class(Some("")), "unsafe_name");
        assert_eq!(sanitize_class(Some("a b")), "unsafe_name");
        assert_eq!(sanitize_class(Some("x\"y")), "unsafe_name");
        assert_eq!(sanitize_class(Some("a\nb")), "unsafe_name");
        assert_eq!(sanitize_class(Some("Klasse\u{e4}")), "unsafe_name");
    }

    #[test]
    fn the_cursor_region_test_is_half_open() {
        let r = PxRect {
            x0: 10,
            y0: 20,
            x1: 30,
            y1: 40,
        };
        assert!(point_in_region((10, 20), r));
        assert!(point_in_region((29, 39), r));
        assert!(!point_in_region((30, 39), r));
        assert!(!point_in_region((29, 40), r));
        assert!(!point_in_region((9, 25), r));
    }

    #[test]
    fn sha256_matches_the_standard_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
        // Crosses a block boundary (55, 56, 64 bytes of padding cases).
        assert_eq!(
            sha256_hex(&[b'a'; 1000]),
            "41edece42d63e8d9bf515a9ba6932e1c20cbc9f5a5d134645adb5db1b9737ea3"
        );
    }

    #[test]
    fn log_lines_are_valid_json_with_escaped_text() {
        let mut j = JsonLine::new();
        j.str("note", "a\"b\\c\n")
            .int("n", 5u8)
            .num("x", f64::NAN)
            .bool("ok", true)
            .diff("d", &d(1.5, 0.25));
        let v: serde_json::Value = serde_json::from_str(&j.build()).unwrap();
        assert_eq!(v["note"], "a\"b\\c\n");
        assert_eq!(v["n"], 5);
        assert_eq!(v["x"], 0.0);
        assert_eq!(v["d"]["mean_abs"], 1.5);
        assert_eq!(v["d"]["pixels"], 100);
    }

    #[test]
    fn the_probe_expires_with_the_other_trial_rules() {
        assert_eq!(BG_PROBE_EXPIRES_MS, crate::start::F10_EXPIRES_MS);
        assert_eq!(BG_PROBE_EXPIRES_MS, crate::popup::POPUP_EXPIRES_MS);
    }
}
