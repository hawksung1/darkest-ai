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

use dd_ui::bgmsg::ProbeStep;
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

/// A harmless clickable the click step may press: registry name and the
/// screen it is valid on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Target {
    pub name: &'static str,
    /// The registry context to look the position up in.
    pub registry: RegistryContext,
    /// What the screen reader must say before anything is sent.
    pub screen: Context,
    /// For popups: the single button the reader must see.
    pub popup_button: Option<PopupButton>,
}

/// Local copy of the registry context choice (the registry type is not
/// `Eq`-friendly for const tables here).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegistryContext {
    Popup,
    Combat,
}

/// The two targets the probe knows. Both are `ui` effects in
/// `docs/design/dd-act.md` section 6 (a tutorial popup's close X, and a hero
/// portrait in combat when no skill is selected). Harmlessness of the second
/// is [unverified]; the first is the preferred one.
pub const TARGETS: [Target; 2] = [
    Target {
        name: "popup_dismiss_close",
        registry: RegistryContext::Popup,
        screen: Context::Popup,
        popup_button: Some(PopupButton::Close),
    },
    Target {
        name: "hero_1",
        registry: RegistryContext::Combat,
        screen: Context::Combat,
        popup_button: None,
    },
];

/// Looks a target up by name.
pub fn target(name: &str) -> Option<Target> {
    TARGETS.iter().copied().find(|t| t.name == name)
}

/// The verified registry entry of a target (`None` = not verified or gone:
/// then nothing is sent).
pub fn registry_entry(t: &Target) -> Option<Clickable> {
    let ctx = match t.registry {
        RegistryContext::Popup => ScreenContext::Popup,
        RegistryContext::Combat => ScreenContext::Combat,
    };
    registry(ctx)
        .into_iter()
        .find(|c| c.name == t.name && c.verified)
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
pub const USAGE: &str = "usage: dd-advisor bg-probe --save-dir DIR --step hover|click (--target NAME | --at X,Y) [options]

Diagnostic (Windows, default off): sends ONE hover (or, after a hover that
visibly worked, ONE click) to the game window as window messages while the
game is NOT in front, then compares window captures (numbers only, no image
is stored). Needs the user's own hardware F10 press for each step, the spare
slot profile_1 (never profile_0), no dd-advisor advise / helper scripts
running at the same time. See docs/design/background-input.md and the
procedure E-BG in docs/phase0-recon.md.

  --save-dir DIR   the spare slot folder (profile_1); only its name and its
                   parent are checked, nothing in it is read
  --step S         hover (one mouse move) or click (move, down, up)
  --target NAME    popup_dismiss_close or hero_1 (registry position; a click
                   needs one of them); hover may use --at instead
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
                    "unknown --target {n:?} (allowed: popup_dismiss_close, hero_1)"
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
            return Err("a click needs --target (popup_dismiss_close or hero_1)".into());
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

/// Reasons the probe refuses to send (empty = go).
#[derive(Debug, Clone, PartialEq)]
pub struct Facts {
    pub now_ms: u128,
    pub spare_slot: bool,
    pub slot_root_detected: bool,
    pub other_slots_quiet: bool,
    pub stop_file: bool,
    pub per_monitor_dpi_aware: bool,
    pub dpi: u32,
    pub client: (i32, i32),
    pub visible: bool,
    pub minimized: bool,
    pub foreground_is_game: bool,
    pub identity_ok: bool,
    pub image_ok: bool,
    pub capture_ok: bool,
    /// The screen reader's context on the "before" capture.
    pub screen: Option<Context>,
    pub popup_button: Option<PopupButton>,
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
    need(f.per_monitor_dpi_aware, "tool_dpi_unaware");
    need(f.dpi == DPI_100, "display_scaling_not_100");
    need(f.client == CLIENT, "client_not_1280x720");
    need(f.visible, "window_hidden");
    need(!f.minimized, "window_minimized");
    need(!f.foreground_is_game, "game_in_front");
    need(f.identity_ok, "process_identity");
    need(f.image_ok, "image_mismatch");
    need(f.capture_ok, "capture_failed");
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

/// Value of `"key":<digits>` in a log line.
fn field_u128(line: &str, key: &str) -> Option<u128> {
    let pat = format!("\"{key}\":");
    let rest = &line[line.find(&pat)? + pat.len()..];
    let end = rest
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(rest.len());
    rest[..end].parse().ok()
}

/// Whether the log text holds a hover record of THIS game process whose
/// verdict was `likely_reacted`, at most [`PRIOR_HOVER_MAX_AGE_MS`] old.
pub fn prior_hover_ok(log: &str, pid: u32, start_ms: u64, now_ms: u128) -> bool {
    log.lines().any(|l| {
        l.contains("\"step\":\"hover\"")
            && l.contains("\"verdict\":\"likely_reacted\"")
            && l.contains("\"sent\":true")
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
            per_monitor_dpi_aware: true,
            dpi: 96,
            client: (1280, 720),
            visible: true,
            minimized: false,
            foreground_is_game: false,
            identity_ok: true,
            image_ok: true,
            capture_ok: true,
            screen: Some(Context::Popup),
            popup_button: Some(PopupButton::Close),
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
                "hero_1",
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
        // A hover needs no prior hover and, without a target, no screen.
        let mut f = facts_ok();
        f.prior_hover_ok = false;
        f.screen = None;
        assert!(blockers(ProbeStep::Hover, None, &f).is_empty());
    }

    #[test]
    fn a_click_needs_a_recent_hover_of_this_process_that_reacted() {
        let line = |ts: u128, pid: u32, start: u64, verdict: &str, step: &str, sent: bool| {
            let mut j = JsonLine::new();
            j.uint("ts_ms", ts)
                .str("step", step)
                .int("pid", pid)
                .int("start_ms", start)
                .bool("sent", sent)
                .str("verdict", verdict);
            j.build()
        };
        let now = 200_000_000u128;
        let ok = line(now - 1000, 7, 55, "likely_reacted", "hover", true);
        assert!(prior_hover_ok(&ok, 7, 55, now));
        assert!(!prior_hover_ok(&ok, 8, 55, now), "other pid");
        assert!(!prior_hover_ok(&ok, 7, 56, now), "other start time");
        assert!(!prior_hover_ok("", 7, 55, now));
        for bad in [
            line(now - 1000, 7, 55, "no_visible_reaction", "hover", true),
            line(now - 1000, 7, 55, "inconclusive", "hover", true),
            line(now - 1000, 7, 55, "likely_reacted", "click", true),
            line(now - 1000, 7, 55, "likely_reacted", "hover", false),
            line(now + 5, 7, 55, "likely_reacted", "hover", true),
            line(
                now - PRIOR_HOVER_MAX_AGE_MS - 1,
                7,
                55,
                "likely_reacted",
                "hover",
                true,
            ),
        ] {
            assert!(!prior_hover_ok(&bad, 7, 55, now), "{bad}");
        }
        // pid 7 must not match pid 77.
        let other = line(now - 1000, 77, 55, "likely_reacted", "hover", true);
        assert!(!prior_hover_ok(&other, 7, 55, now));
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
