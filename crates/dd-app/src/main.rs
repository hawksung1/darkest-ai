//! The shipped `dd-advisor` executable.
//!
//! `dd-advisor advise`: read-only advice mode. Watches a spare save slot
//! (never `profile_0`), and after every new battle write shows the rule
//! Brain's ranked actions and the fight win probability: as a click-through
//! overlay over the game window (Windows, `--overlay`), as one PNG per
//! decision, and as one JSON line per decision in `advice.jsonl`.
//! `--once DIR` advises a copy of a save folder once (offline testing).
//! Nothing is ever written to the save or game folders.

use std::cell::RefCell;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use dd_app::actwire::{self, ActController, ActFlags, ActMode};
use dd_app::advice::AdviceOptions;
use dd_app::live::{self, AdviceRecord, SaveWatch};
use dd_app::screen::{self, ScreenRead};
use dd_brain::RuleBrain;
use dd_sim::{Content, SimRules};
use dd_ui::{AnchorSet, Catalog, FontSet, HudModel, LayoutOptions, Renderer, render_hud};

const USAGE: &str = "usage: dd-advisor advise (--save-dir DIR | --once DIR) [options]

  --save-dir DIR     spare save slot to watch (read-only; profile_0 is refused)
  --once DIR         advise the save files in DIR once and exit (e.g. a copy)
  --game-dir DIR     game install (read-only; default $DD_GAME_DIR or Steam detection)
  --out-dir DIR      advice.jsonl and frames/ go here (default logs\\advice next to
                     the exe; never inside the save or game folders)
  --seconds N        how long to watch (default 900)
  --rollouts N       simulator rollouts per legal action for the percents (default 200)
  --headline WHICH   headline numbers: both (default), expedition or campaign
  --settings FILE    settings file (`headline_scopes = both|expedition|campaign`);
                     --headline overrides it
  --size WxH         PNG frame size (default 1280x720)
  --no-png           do not write PNG frames
  --settle-ms N      wait until the save files are unchanged this long (default 250)
  --overlay          Windows: show the HUD over the game window (click-through)
  --hide-in-background  hide the overlay while another window is in front
                     (default: stays over the game; hidden only when the
                     game is minimized or closed)
  --locale TAG       catalog locale: en, ko or auto (default auto: $DD_ADVISOR_LOCALE,
                     then the Windows UI language, then en)
  --no-screen        with --overlay: do not read the game screen (saves only)
  --dump-frames N    save every Nth captured game frame as PNG under OUT/capture
  --capture-in-background
                     read the game's own window (PrintWindow) also while
                     another window is in front (D-063 experiment; never
                     the screen-copy fallback then)
                     (calibration; contains game graphics, local only)
  --popup-first-start
                     D-076 (default OFF; the head sets it only after the
                     profile-switch experiment and a security review): let a
                     popup that is already up when no battle was played be
                     anchored by the game process and the profile_1 save
                     (30 s stable, one click per advisor run; see
                     docs/research/popup-first-start.md)
  --no-f10           D-081: do not listen for the user's F10 (then no first
                     click of a run can start: fail closed)
  --auto-first-click
                     D-081 (default OFF): restore the D-064 automatic first
                     combat click that needs no F10. Without this flag the
                     first combat click of a run needs the user's F10 press
                     (docs/design/f10-start.md)
  --act-dry-run      Windows, with --overlay: show on the HUD what the Actuator
                     WOULD click (target, pixel, percent, the gates that would
                     still refuse). Sends no input and installs no input backend
  --act              Windows, with --overlay (default OFF): carry out the chosen
                     action with the mouse, one click at a time, in single-step
                     mode, only in a spare slot. Every click needs the HUD badge
                     first and your hardware F9 press; the emergency stop key,
                     the STOP file and moving the mouse stop it (docs/design/
                     dd-act.md section 12). Targets that were not measured stay
                     refused with a reason on the HUD
  --act-auto         with --act: ask to turn on auto-play (needs one more F9;
                     irreversible actions still need F9 each time)

  --screen-recog FILE
                     default OFF: also recognise the hamlet, building panels,
                     roster, preparation, camp, loot, curio and menu from the
                     calibrated probes in FILE (gitignored; made by
                     `dd-advisor screen-calib`, docs/playtest/screen-calibration.md)
                     and log the stable screen as `screen_recog` lines. An
                     unmeasured screen is never reported. No input is sent.

  dd-advisor screen-calib ...   calibrate the probes from screenshots (offline)";

#[derive(Debug)]
struct Args {
    save_dir: Option<PathBuf>,
    once: Option<PathBuf>,
    game_dir: PathBuf,
    out_dir: PathBuf,
    seconds: u64,
    rollouts: u32,
    size: (u32, u32),
    png: bool,
    settle_ms: u64,
    overlay: bool,
    hide_in_background: bool,
    /// `--show-in-background` given explicitly.
    show_in_background_explicit: bool,
    locale: String,
    /// `--headline`, overrides the settings file.
    headline: Option<dd_ui::HeadlineScopes>,
    /// `--settings`: a settings file (design 8).
    settings: Option<PathBuf>,
    /// Read the game screen (overlay mode) as the fast live source.
    screen: bool,
    /// Save every Nth captured frame (calibration; local logs only).
    dump_frames: u32,
    capture_in_background: bool,
    /// `--popup-first-start` (D-076, default off).
    popup_first_start: bool,
    /// `--no-f10` (D-081): no F10 listener (fail closed).
    no_f10: bool,
    /// `--auto-first-click` (D-081, default off): the D-064 first click
    /// needs no F10 (the behaviour before D-081).
    auto_first_click: bool,
    /// `--act` / `--act-dry-run` / `--act-auto`: the Actuator wiring (off by
    /// default; `dd_app::actwire`).
    act: ActFlags,
    /// `--screen-recog FILE` (default off): calibrated screen probes.
    screen_recog: Option<PathBuf>,
}

/// The game install from `$DD_GAME_DIR`, else Steam detection (registry +
/// `libraryfolders.vdf`); empty when neither finds it (then `Session::new`
/// reports it).
fn default_game_dir() -> PathBuf {
    std::env::var_os("DD_GAME_DIR")
        .map(PathBuf::from)
        .or_else(|| detection().game_dir)
        .unwrap_or_default()
}

fn detection() -> dd_save::steam::Detection {
    dd_save::steam::detect_system(&dd_save::steam::SteamConfig::default())
}

/// The default output folder: `logs/advice` next to the executable.
fn default_out_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(|d| d.join("logs").join("advice")))
        .unwrap_or_else(|| PathBuf::from("logs").join("advice"))
}

fn canon_text(p: &Path) -> String {
    dd_save::steam::canonical_text(p)
}

/// The nearest ancestor of `p` that holds a `.git` entry.
fn git_root(p: &Path) -> Option<PathBuf> {
    p.ancestors()
        .find(|a| a.join(".git").exists())
        .map(Path::to_path_buf)
}

/// Refuses an output folder inside the Steam save tree, any `profile_N`
/// folder, the save folder being read or the game install (review
/// 2026-12-12 M-5: rule 1, nothing is written there).
fn check_out_dir(out: &Path, save_dir: Option<&Path>, game_dir: &Path) -> Result<(), String> {
    let det = detection();
    let mut forbidden: Vec<String> = det
        .accounts
        .iter()
        .filter_map(|a| a.remote_dir.as_deref().map(canon_text))
        .collect();
    if let Some(s) = save_dir {
        forbidden.push(canon_text(s));
        if let Some(remote) = s.parent() {
            forbidden.push(canon_text(remote));
        }
    }
    if !game_dir.as_os_str().is_empty() {
        forbidden.push(canon_text(game_dir));
    }
    if dd_save::steam::has_parent_dir(out) {
        return Err(format!("--out-dir {} must not contain '..'", out.display()));
    }
    let o = canon_text(out);
    // Inside a git working tree, output only under a `logs` folder (git-
    // ignored), so frames and logs cannot end up in a commit.
    if let Some(root) = git_root(Path::new(&o))
        && !Path::new(&o)
            .strip_prefix(&root)
            .ok()
            .is_some_and(|rel| rel.components().any(|c| c.as_os_str() == "logs"))
    {
        return Err(format!(
            "--out-dir {} is inside a git working tree but not under a logs folder",
            out.display()
        ));
    }
    let mentions_save_tree = dd_save::folder::path_mentions_profile_zero(out)
        || o.to_ascii_lowercase().contains("262060");
    if mentions_save_tree || dd_save::steam::path_inside_any(&o, &forbidden) {
        return Err(format!(
            "--out-dir {} is inside the save or game folders; choose another folder",
            out.display()
        ));
    }
    Ok(())
}

fn parse(mut it: impl Iterator<Item = String>) -> Result<Args, String> {
    let mut a = Args {
        save_dir: None,
        once: None,
        game_dir: default_game_dir(),
        out_dir: default_out_dir(),
        seconds: 900,
        rollouts: 200,
        size: (1280, 720),
        png: true,
        settle_ms: 250,
        overlay: false,
        hide_in_background: false,
        show_in_background_explicit: false,
        locale: "auto".into(),
        headline: None,
        settings: None,
        screen: true,
        dump_frames: 0,
        capture_in_background: false,
        popup_first_start: false,
        no_f10: false,
        auto_first_click: false,
        act: ActFlags::default(),
        screen_recog: None,
    };
    let (mut act_live, mut act_dry, mut act_auto) = (false, false, false);
    while let Some(arg) = it.next() {
        let mut val = |name: &str| it.next().ok_or(format!("{name} needs a value"));
        match arg.as_str() {
            "--save-dir" => a.save_dir = Some(PathBuf::from(val("--save-dir")?)),
            "--once" => a.once = Some(PathBuf::from(val("--once")?)),
            "--game-dir" => a.game_dir = PathBuf::from(val("--game-dir")?),
            "--out-dir" => a.out_dir = PathBuf::from(val("--out-dir")?),
            "--seconds" => a.seconds = val("--seconds")?.parse().map_err(|_| "bad --seconds")?,
            "--rollouts" => {
                a.rollouts = val("--rollouts")?.parse().map_err(|_| "bad --rollouts")?
            }
            "--size" => {
                let v = val("--size")?;
                let (w, h) = v.split_once(['x', 'X']).ok_or("--size wants WxH")?;
                let w: u32 = w.parse().map_err(|_| "bad width")?;
                let h: u32 = h.parse().map_err(|_| "bad height")?;
                if !(64..=16384).contains(&w) || !(64..=16384).contains(&h) {
                    return Err("--size out of range (64..16384)".into());
                }
                a.size = (w, h);
            }
            "--no-png" => a.png = false,
            "--settle-ms" => {
                a.settle_ms = val("--settle-ms")?.parse().map_err(|_| "bad --settle-ms")?
            }
            "--overlay" => a.overlay = true,
            "--show-in-background" => {
                a.hide_in_background = false;
                a.show_in_background_explicit = true;
            }
            "--hide-in-background" => a.hide_in_background = true,
            "--locale" => a.locale = val("--locale")?,
            "--headline" => {
                let v = val("--headline")?;
                a.headline = Some(
                    dd_ui::HeadlineScopes::parse(&v)
                        .ok_or("--headline wants both, expedition or campaign")?,
                );
            }
            "--settings" => a.settings = Some(PathBuf::from(val("--settings")?)),
            "--no-screen" => a.screen = false,
            "--capture-in-background" => a.capture_in_background = true,
            "--popup-first-start" => a.popup_first_start = true,
            "--no-f10" => a.no_f10 = true,
            "--auto-first-click" => a.auto_first_click = true,
            "--act" => act_live = true,
            "--act-dry-run" => act_dry = true,
            "--act-auto" => act_auto = true,
            "--screen-recog" => a.screen_recog = Some(PathBuf::from(val("--screen-recog")?)),
            "--dump-frames" => {
                a.dump_frames = val("--dump-frames")?
                    .parse()
                    .map_err(|_| "bad --dump-frames")?
            }
            "-h" | "--help" => return Err(String::new()),
            other => return Err(format!("unknown argument {other:?}")),
        }
    }
    // Capturing in the background hides the panel in the background unless
    // the user asked to show it (review of #24: a topmost panel would sit
    // over the user's own work).
    if a.capture_in_background && !a.show_in_background_explicit {
        a.hide_in_background = true;
    }
    if a.save_dir.is_some() == a.once.is_some() {
        return Err("give exactly one of --save-dir and --once".into());
    }
    a.act = ActFlags::from_switches(act_live, act_dry, act_auto)?;
    if a.act.mode != ActMode::Off && (!a.overlay || a.save_dir.is_none() || !a.screen) {
        return Err(
            "--act and --act-dry-run need --overlay with --save-dir (and a screen reader: no --no-screen)"
                .into(),
        );
    }
    Ok(a)
}

impl Args {
    /// Headline scopes: the command line over the settings file over the
    /// default (`both`).
    fn headline_scopes(&self) -> dd_ui::HeadlineScopes {
        self.headline.unwrap_or_else(|| {
            self.settings
                .as_deref()
                .map(|p| dd_ui::Settings::load(p).headline_scopes)
                .unwrap_or_default()
        })
    }
}

fn tiny_skia_from(rgba: Vec<u8>, w: u32, h: u32) -> Option<dd_ui::Pixmap> {
    let size = dd_ui::tiny_skia_size(w, h)?;
    dd_ui::Pixmap::from_vec(rgba, size)
}

/// A hash of a captured frame (every 7th byte; idle animations change many
/// pixels each frame) to tell a fresh frame from a repeated one.
#[cfg_attr(not(any(windows, feature = "win32-typecheck")), allow(dead_code))]
fn frame_hash(px: &[u8]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    px.len().hash(&mut h);
    for b in px.iter().step_by(7) {
        b.hash(&mut h);
    }
    h.finish()
}

/// D-064 expiry: 2026-12-26 00:00 KST (2026-12-25 15:00 UTC) unless renewed.
const FIRST_CLICK_EXPIRES_MS: u128 = 1_798_210_800_000;
/// D-064: the advisor must have run this long before a first click.
const FIRST_CLICK_MIN_UPTIME_MS: u128 = 30_000;
/// D-064/D-065: the watched slot's raid file must be at most this old
/// (D-065 raised it from 15 min to 6 h; the identity proof is carried by
/// the stable strict party check and the idle watched slot instead).
const FIRST_CLICK_MAX_RAID_AGE_MS: u128 = 6 * 60 * 60 * 1000;
/// D-065: heartbeats in a row with the strict party check passing on an
/// unchanged screen state.
const FIRST_CLICK_PARTY_STREAK: u32 = 5;
/// D-065: HP tolerance of the strict party check (was 0.10 under D-064).
const FIRST_CLICK_HP_TOLERANCE: f32 = 0.05;
/// D-064: heartbeats in a row that must show the battle screen.
const FIRST_CLICK_COMBAT_STREAK: u32 = 5;

/// Inputs of the D-064 first-click gate (see `first_click_allowed`).
struct FirstClick {
    now_ms: u128,
    uptime_ms: u128,
    profile: Option<u8>,
    combat_streak: u32,
    party_matches: bool,
    /// D-065: heartbeats in a row the strict check passed with the same
    /// screen state (HP and acting hero unchanged).
    party_stable_streak: u32,
    /// D-065: the watched slot's own folder and entries did not change
    /// since the advisor started (the game is idle on it).
    watched_slot_idle: bool,
    save_in_battle: bool,
    raid_mtime_ms: Option<u128>,
    slot_root_detected: bool,
    other_slots_quiet: bool,
    battle_seen_ms: Option<u128>,
    /// The first battle this advisor run saw (never reset).
    first_battle_ms: Option<u128>,
}

/// D-064 (user-approved, expires 2026-12-26): the first click of a battle
/// that was already running when the advisor started may go ahead without
/// `slot_live` (which needs a raid write after the battle appeared; the game
/// writes none until a hero acts) only if ALL hold: the watched slot is
/// profile_1 under the detected Steam account's save folder; the advisor
/// has run >= 30 s; the battle screen in 5
/// consecutive heartbeats; the strict party check passed within 10 s (hero
/// count, HP within 0.10, the acting hero is the save's battle record's);
/// the save says a battle is running; its raid file is <= 15 min old;
/// every other slot (profile_0 and any other campaign) has no raid file
/// and nothing in it (or the folder itself) changed since the advisor
/// started (`slot_quiet`, names and times only; a missing profile_0 fails
/// closed); this is the first battle this advisor run saw and the save
/// predates it; not expired. The helpers allow it
/// only when no action was done since this battle appeared; afterwards the
/// normal rule (a raid write after the previous action) applies again.
#[cfg(test)]
fn first_click_allowed(f: &FirstClick) -> bool {
    first_click_blockers(f).is_empty()
}

/// Every failed D-064 condition by name (empty = the gate is open), so a
/// closed gate is explainable in the heartbeat (`first_click_blockers`).
/// Reporting only: nothing here sends input or relaxes a condition.
fn first_click_blockers(f: &FirstClick) -> Vec<&'static str> {
    let mut out = Vec::new();
    let mut need = |ok: bool, name: &'static str| {
        if !ok {
            out.push(name);
        }
    };
    need(f.now_ms < FIRST_CLICK_EXPIRES_MS, "expired");
    need(f.profile == Some(1), "not_profile_1");
    need(f.uptime_ms >= FIRST_CLICK_MIN_UPTIME_MS, "uptime");
    need(
        f.combat_streak >= FIRST_CLICK_COMBAT_STREAK,
        "screen_streak",
    );
    need(f.party_matches, "party_mismatch");
    need(
        f.party_stable_streak >= FIRST_CLICK_PARTY_STREAK,
        "party_not_stable",
    );
    need(f.watched_slot_idle, "watched_slot_changed");
    need(f.save_in_battle, "save_not_in_battle");
    need(
        f.raid_mtime_ms
            .is_some_and(|m| m <= f.now_ms && f.now_ms - m <= FIRST_CLICK_MAX_RAID_AGE_MS),
        "raid_age",
    );
    need(f.slot_root_detected, "save_folder_not_detected");
    need(f.other_slots_quiet, "other_slots_not_quiet");
    // One first click per advisor run: only in the first battle it saw,
    // and only while the save still predates that battle (once the game
    // writes during it, slot_live takes over).
    need(f.battle_seen_ms.is_some(), "battle_start_unknown");
    need(
        f.battle_seen_ms.is_none() || f.battle_seen_ms == f.first_battle_ms,
        "not_first_battle",
    );
    need(
        f.raid_mtime_ms
            .zip(f.battle_seen_ms)
            .is_none_or(|(m, b)| m <= b),
        "save_written_in_battle",
    );
    out
}

/// D-081: the first combat click of a run needs the user's F10 grant on top
/// of every D-064/D-065 gate (default); `--auto-first-click` restores the
/// behaviour before D-081. The D-064 blockers are never reduced.
fn first_click_blockers_with_f10(
    mut d064: Vec<&'static str>,
    needs_f10: bool,
    combat_grant: bool,
) -> Vec<&'static str> {
    if needs_f10 && !combat_grant {
        d064.push("f10_not_pressed");
    }
    d064
}

/// The D-064 other-slot listing (entry names and modification times only),
/// allowed only before the D-064 exception expires (2026-12-26 00:00 KST, the
/// same expiry as the other trial rules): at or after it nothing is listed
/// and the answer is "not quiet", so every gate that needs it fails closed.
fn other_slots_quiet_before_expiry(root: &Path, since_ms: u128, now_ms: u128) -> bool {
    now_ms < FIRST_CLICK_EXPIRES_MS
        && dd_app::slot_quiet::other_slots_quiet(root, "profile_1", since_ms)
}

/// D-064: the watched slot's parent folder, if it is the save folder of an
/// account that Steam detection reports (canonical paths compared).
/// Anything else (a copy, another folder) keeps the first-click gate shut.
fn detected_slot_root(save_dir: &Path) -> Option<PathBuf> {
    let parent = std::fs::canonicalize(save_dir.parent()?).ok()?;
    let det = dd_save::steam::detect_system(&dd_save::steam::SteamConfig::default());
    det.accounts
        .iter()
        .filter_map(|a| a.remote_dir.as_deref())
        .filter_map(|d| std::fs::canonicalize(d).ok())
        .any(|d| d == parent)
        .then_some(parent)
}

/// D-065: heartbeats in a row the strict party check passed on an unchanged
/// screen state (same HP percentages and acting hero), each on a NEW screen
/// reading. A failed check resets to 0; a changed state starts again at 1;
/// a heartbeat without a new reading does not count (five heartbeats on a
/// single reading never reach the streak).
fn next_party_streak(
    prev: u32,
    ok: bool,
    new_reading: bool,
    sig: Option<&[i32]>,
    last: Option<&[i32]>,
) -> u32 {
    match (ok, sig) {
        (false, _) | (true, None) => 0,
        (true, Some(_)) if !new_reading => prev,
        (true, Some(s)) if last == Some(s) => prev.saturating_add(1),
        (true, Some(_)) => 1,
    }
}

/// D-064 strict party check (no learned portraits needed).
fn first_party_matches(
    screen_bars: usize,
    save_heroes: usize,
    hero_hp: &[(f32, f32)],
    screen_actor: Option<u8>,
    save_actor: Option<u8>,
) -> bool {
    let n = save_heroes.min(4);
    n > 0
        && screen_bars == n
        && hero_hp.len() == n
        && hero_hp
            .iter()
            .all(|(a, b)| (a - b).abs() <= FIRST_CLICK_HP_TOLERANCE)
        && screen_actor.is_some()
        && screen_actor == save_actor
}

/// How long an advice record waits for its overlay frame before it is
/// written without one (see `Session::flush_unrendered`).
const PENDING_MAX: Duration = Duration::from_millis(500);

/// Whether a presented frame drew the Actuator's confirm text. The small
/// adapter between the renderer's report (`Scene::note_keys`, the keys of the
/// notes it drew) and the controller's `confirm_visible`; when the renderer
/// gets a richer presented-frame report this is the one place to change.
fn presented_confirm_text(drawn_note_keys: &[String]) -> bool {
    drawn_note_keys
        .iter()
        .any(|k| matches!(k.as_str(), "act-confirm" | "act-confirm-auto"))
}

/// The dd-advisor processes other than this one (review F1 of PR #86).
#[cfg_attr(not(any(windows, feature = "win32-typecheck", test)), allow(dead_code))]
fn other_advisor_pids(all: &[u32], me: u32) -> Vec<u32> {
    all.iter().copied().filter(|p| *p != me).collect()
}

/// Appends `,"key":value` pairs to a one-line JSON object. Exactly one
/// closing brace is removed: a field that ends in a nested object (the walk
/// target) keeps its own brace. (`trim_end_matches('}')` removed both and
/// made every heartbeat with a walk target invalid JSON, so the PC helpers
/// could not parse it.)
fn append_json_fields(line: &str, fields: &str) -> String {
    let body = line.strip_suffix('}').unwrap_or(line);
    format!("{body}{fields}}}")
}

/// One `heartbeat` line (see `Session::heartbeat`).
///
/// `act_live` (security review B1 of PR #86): while the Actuator wiring is
/// live (`--act`) it is the only clicker. The line then says
/// `"act_live":true` and publishes `slot_live:false` and `agree:false`
/// (the real values stay inside this process), so no helper can take its
/// ordinary D-061 path either: the helpers also refuse on `act_live`
/// itself before any path (`Test-ActLive` in `firstclick.ps1`).
#[allow(clippy::too_many_arguments)]
fn heartbeat_line(
    unix_ms: u128,
    profile: Option<u8>,
    screen: &str,
    slot_live: bool,
    agree: Option<(bool, u128)>,
    raid_mtime_ms: Option<u128>,
    panel_visible: bool,
    act_live: bool,
) -> String {
    let slot_live = slot_live && !act_live;
    let agree = agree.filter(|_| !act_live);
    format!(
        "{{\"kind\":\"heartbeat\",\"unix_ms\":{unix_ms},\"act_live\":{act_live},\"profile\":{},\"screen\":\"{screen}\",\"slot_live\":{slot_live},\"agree\":{},\"agree_age_ms\":{},\"raid_mtime_ms\":{},\"panel_visible\":{panel_visible},\"pid\":{}}}",
        profile.map_or("null".into(), |p| p.to_string()),
        agree.is_some_and(|(a, _)| a),
        agree.map_or("null".into(), |(_, age)| age.to_string()),
        raid_mtime_ms.map_or("null".into(), |m| m.to_string()),
        std::process::id()
    )
}

/// D-066 battle-state signature: the screen's context, HP bars (5 %
/// steps) and debounced acting hero, plus the save's state hash (`None`:
/// no save). The selected skill is left out on purpose.
fn state_sig(key: &screen::ScreenKey, save_hash: Option<u64>) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (key.0, key.1, key.2, key.3, save_hash).hash(&mut h);
    h.finish()
}

/// D-066: the signature and since when it is unchanged: the previous
/// `since` while the signature stays, `now` when it changes (or is new).
fn next_state_sig(prev: Option<(u64, u128)>, sig: u64, now: u128) -> (u64, u128) {
    match prev {
        Some((old, since)) if old == sig => (sig, since),
        _ => (sig, now),
    }
}

/// Slack for the raid write that starts a battle versus the moment the
/// screen first showed that battle (the write can land a little earlier).
const BATTLE_START_SLACK_MS: u128 = 2000;

/// How long the reading must stay "unknown" before the overlay shows the
/// n/a box (transitions and animations flicker through it).
const UNKNOWN_BOX_AFTER: Duration = Duration::from_secs(2);

/// Whether the battle on screen is being played in the watched slot
/// (review P15-B3, combat-scoped, fail closed): the screen shows a battle,
/// the slot's save says a battle is running, and its raid file was written
/// at or after the moment the screen first showed this battle (minus
/// [`BATTLE_START_SLACK_MS`]). A battle in another profile does not write
/// this slot's raid file, so a file that predates the battle on screen
/// fails, even when the party looks the same.
fn slot_live_in_combat(
    combat_on_screen: bool,
    save_in_battle: bool,
    raid_mtime_ms: Option<u128>,
    battle_seen_ms: Option<u128>,
) -> bool {
    match (raid_mtime_ms, battle_seen_ms) {
        (Some(m), Some(seen)) => {
            combat_on_screen && save_in_battle && m + BATTLE_START_SLACK_MS >= seen
        }
        _ => false,
    }
}
/// HP tolerance of the screen-vs-save party check behind `agree`.
const AGREE_HP_TOLERANCE: f32 = 0.15;

/// Whether the party on screen is the watched slot's party (review P15-B3):
/// as many hero bars as the save has heroes (at most 4), every hero's HP
/// within [`AGREE_HP_TOLERANCE`] of the save, and in a battle the acting
/// hero's skill-bar portrait must be one learned for a hero of this slot
/// (`portrait_ok`: `None` = no acting hero on screen, e.g. a monster turn,
/// which is not evidence either way and so not agreement). The screen
/// reader does not read classes; the learned portrait stands in for them.
fn party_agrees(
    screen_bars: usize,
    save_heroes: usize,
    hero_hp: &[(f32, f32)],
    combat: bool,
    portrait_ok: Option<bool>,
) -> bool {
    let n = save_heroes.min(4);
    if n == 0 || screen_bars != n || hero_hp.len() != n {
        return false;
    }
    if hero_hp
        .iter()
        .any(|(a, b)| (a - b).abs() > AGREE_HP_TOLERANCE)
    {
        return false;
    }
    !combat || portrait_ok == Some(true)
}

fn unix_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

/// Advice to precompute for one save: one record per screen reading.
struct PrecomputeJob {
    save_hash: u64,
    snapshot: dd_save::views::BattleSnapshot,
    reads: Vec<ScreenRead>,
    opts: AdviceOptions,
}

type PrecomputeResult = ((u64, Option<screen::ScreenKey>), (HudModel, AdviceRecord));

/// The precompute worker thread (lower priority work, off the UI thread).
fn spawn_precompute(
    content: std::sync::Arc<Content>,
) -> (
    std::sync::mpsc::Sender<PrecomputeJob>,
    std::sync::mpsc::Receiver<PrecomputeResult>,
) {
    let (tx, jobs) = std::sync::mpsc::channel::<PrecomputeJob>();
    let (res_tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        // Background priority: precompute is speculative and must never
        // slow the game or the overlay (review follow-up).
        #[cfg(any(windows, feature = "win32-typecheck"))]
        if !dd_ui::win32::lower_current_thread_priority() {
            eprintln!("warning: precompute thread priority not lowered");
        }
        let brain = RuleBrain::default();
        while let Ok(mut job) = jobs.recv() {
            // Only the newest job matters.
            while let Ok(newer) = jobs.try_recv() {
                job = newer;
            }
            for r in &job.reads {
                let v = live::advise_live(&brain, &content, &job.snapshot, Some(r), job.opts);
                if res_tx.send(((job.save_hash, Some(r.key())), v)).is_err() {
                    return;
                }
            }
        }
    });
    (tx, rx)
}

/// Most frames `--dump-frames` saves in one run (about 1-2 MB each at
/// 720p, so at most ~0.5 GB).
const MAX_DUMP_FRAMES: u32 = 300;

/// Everything the advise loop owns.
struct Session {
    content: std::sync::Arc<Content>,
    brain: RuleBrain,
    opts: AdviceOptions,
    cat: Catalog,
    renderer: Renderer,
    layout: LayoutOptions,
    /// Show the overlay panel (false outside battles).
    visible: bool,
    log: File,
    out_dir: PathBuf,
    png: bool,
    size: (u32, u32),
    next_id: u64,
    last_hash: Option<u64>,
    model: HudModel,
    /// Last save snapshot (structure and ground truth).
    save: Option<live::WatchedSnapshot>,
    /// Last screen reading, its coarse key and when it was taken.
    screen: Option<(ScreenRead, Instant)>,
    screen_key: Option<screen::ScreenKey>,
    /// `--screen-recog`: the last stable probe/reader recognition.
    recognised: Option<dd_app::screenrec::Reading>,
    /// D-066: signature of the battle state (screen HP bars, context and
    /// debounced actor; the save's state hash) and since when it has been
    /// unchanged (unix ms).
    state_sig: Option<(u64, u128)>,
    /// A record waiting for the render time of its frame (overlay path).
    pending: Option<(AdviceRecord, Instant)>,
    /// Write the record at the next rendered frame instead of at once.
    defer_log: bool,
    /// Acting-hero debounce: (last read actor, consecutive reads) and the
    /// last actor that was stable for 3 reads.
    actor_streak: (Option<u8>, u8),
    stable_actor: Option<u8>,
    /// Portraits learned this run, the last portrait read, and the source
    /// of the last screen actor decision.
    portraits: screen::PortraitBook,
    last_portrait: Option<screen::Portrait>,
    actor_source: &'static str,
    logged_actor: Option<u8>,
    /// When advice was last recomputed for an HP-only screen change.
    last_hp_advice: Instant,
    /// Save every Nth captured frame as PNG under out-dir/capture (0 = off).
    dump_every: u32,
    dump_count: u32,
    dumped: u32,
    /// Spare slot watched (from `--save-dir`), and when the last heartbeat
    /// line was written (see `heartbeat`).
    profile: Option<u8>,
    last_heartbeat: Option<Instant>,
    /// Last screen-vs-save party check (`party_agrees`) and when.
    agree: Option<(bool, Instant)>,
    /// When the screen first showed the current battle (unix ms), and since
    /// when it shows something else (a battle ends after 3 s off screen).
    battle_seen_ms: Option<u128>,
    non_combat_since: Option<Instant>,
    /// D-064 first-click gate state: when the advisor started (unix ms and
    /// instant), consecutive heartbeats with the battle screen, the last
    /// strict screen-vs-save party check, and the profile_0 folder (its
    /// entry names and modification times only are read).
    started_ms: u128,
    started_at: Instant,
    combat_streak: u32,
    first_party: Option<(bool, Instant)>,
    /// D-065: the screen state of the last strict check (HP in percent and
    /// the acting hero), and heartbeats in a row it passed unchanged.
    first_party_sig: Option<Vec<i32>>,
    last_streak_sig: Option<Vec<i32>>,
    last_streak_reading: Option<Instant>,
    party_stable_streak: u32,
    /// The Steam account's save folder (the watched slot's parent) when it
    /// is the one Steam detection reports; otherwise None and the first-click
    /// gate never opens (D-064 review). Plus the first battle seen.
    slot_root: Option<PathBuf>,
    first_battle_ms: Option<u128>,
    /// Dungeon walking (docs/design/dungeon-walk.md): plan, badge, gate.
    walk: dd_app::walk::WalkState,
    /// D-073 (accepted): popup readings, the last time `slot_live` held,
    /// and whether the overlay currently shows the popup badge.
    popup: dd_app::popup::PopupTracker,
    popup_chain: dd_app::popup::PopupChain,
    /// D-076: the `process_save` anchor and whether `--popup-first-start`
    /// was given (off: never anchors).
    popup_first_start: bool,
    /// F4: the compiled-in latch (`popup::POPUP_FIRST_START_LATCH`, false
    /// until E7 is reviewed); a field only so tests can flip it.
    first_start_latch: bool,
    first_start: dd_app::popup::FirstStartAnchor,
    /// D-081: the F10 consent tracker, whether the key listener runs (the
    /// overlay installs it), the press and stop-chord events waiting for the
    /// next heartbeat, the STOP file path, whether the game was in front at
    /// the last poll, how long a combat badge has been presented, and the
    /// `--auto-first-click` switch (default off: the first combat click
    /// needs the F10 grant).
    start: dd_app::start::StartConsent,
    f10_listening: bool,
    f10_press_pending: Option<u128>,
    f10_cancel_pending: bool,
    stop_path: Option<PathBuf>,
    foreground: Option<(bool, Instant)>,
    combat_badge_since: Option<Instant>,
    auto_first_click: bool,
    /// `--act` was given: the process is a live Actuator run from its
    /// start to its end (review A-e of PR #86). Derived from the arguments,
    /// not from whether the controller exists, so the heartbeat tells the
    /// helpers to stand down before the controller is installed and after
    /// it could ever be dropped.
    act_requested_live: bool,
    /// D-081 review B3: the F10 popup route's latch
    /// (`start::POPUP_F10_ANCHOR_LATCH`, false); a field only so tests can
    /// flip it.
    f10_popup_latch: bool,
    /// Followed Darkest process (id, creation unix ms) and when it was read.
    game_identity: Option<(dd_app::popup::GameIdentity, Instant)>,
    /// The overlay's popup state (button, anchor, badge clock) and the
    /// badge anchors of the last presented frame (M3).
    popup_display: dd_app::popup::PopupDisplay,
    presented_badges: Vec<dd_ui::AnchorId>,
    popup_view: bool,
    /// The Actuator wiring (`--act`, `--act-dry-run`); None = off. Plus the
    /// latest D-064 first-click verdict and D-073 popup anchor of the
    /// heartbeat that it needs (it replaces the helpers as the one clicker
    /// when live, see `heartbeat`).
    act: Option<ActController>,
    first_click_verdict: Option<(bool, Instant)>,
    popup_verdict: Option<(u128, Instant)>,
    /// A screen the reader does not recognise has been steady long enough
    /// that the overlay shows the n/a box (`hudbox::not_recognised_model`).
    na_view: bool,
    /// Since when the reading has been "unknown" without a break.
    unknown_since: Option<Instant>,
    /// What the last presented frame showed (any view): the box clock and
    /// the rows really drawn. Heartbeat `box_*` fields come from here.
    box_view: Option<dd_app::hudbox::View>,
    box_clock: dd_app::hudbox::BoxClock,
    box_drawn: Option<dd_ui::Presented>,
    /// Precompute worker: jobs out, results back.
    pre_tx: std::sync::mpsc::Sender<PrecomputeJob>,
    pre_rx: std::sync::mpsc::Receiver<PrecomputeResult>,
    /// Advice precomputed per (save, screen key), see `precompute`.
    cache: std::collections::HashMap<(u64, Option<screen::ScreenKey>), (HudModel, AdviceRecord)>,
}

impl Session {
    fn new(args: &Args) -> Result<Session, String> {
        let t0 = Instant::now();
        let data = dd_data::load_dir(&args.game_dir)
            .map_err(|e| format!("game data at {}: {e}", args.game_dir.display()))?;
        let mut content = Content::from_game_data(&data, SimRules::fallback());
        content.mode_monster_max_hp = dd_data::mode_monster_max_hp_modifiers(&args.game_dir)
            .into_iter()
            .map(|(k, v)| (k, v as f32))
            .collect();
        eprintln!(
            "game data loaded in {:.1} s ({} heroes, {} monsters)",
            t0.elapsed().as_secs_f32(),
            content.heroes.len(),
            content.monsters.len()
        );
        Session::with_content(args, content)
    }

    /// The session around already compiled game data (tests build it from
    /// an empty [`GameData`](dd_data::GameData)).
    fn with_content(args: &Args, content: Content) -> Result<Session, String> {
        std::fs::create_dir_all(args.out_dir.join("frames"))
            .map_err(|e| format!("creating {}: {e}", args.out_dir.display()))?;
        let log = OpenOptions::new()
            .create(true)
            .append(true)
            .open(args.out_dir.join("advice.jsonl"))
            .map_err(|e| format!("opening advice.jsonl: {e}"))?;
        let cat = Catalog::for_locale(&dd_ui::i18n::auto_locale(&args.locale));
        // Best effort; without the system Hangul font Hangul shows as boxes.
        let (fonts, hangul) = FontSet::for_catalog(&cat);
        if cat.needs_hangul() && !hangul {
            eprintln!("warning: no Hangul font (malgun.ttf); Korean text will show as boxes");
        }
        let mut model = HudModel::empty();
        model.notes = vec!["live-not-in-battle".into()];
        let content = std::sync::Arc::new(content);
        let (pre_tx, pre_rx) = spawn_precompute(std::sync::Arc::clone(&content));
        Ok(Session {
            content,
            brain: RuleBrain::default(),
            opts: AdviceOptions {
                rollouts: args.rollouts,
                // Rows and badges are P(this is the best press) over all
                // legal actions (D-068); the headline is "n/a" until the
                // expedition and campaign simulations exist.
                per_action: true,
                ..AdviceOptions::default()
            },
            cat,
            renderer: Renderer::new(fonts),
            layout: LayoutOptions {
                headline_scopes: args.headline_scopes(),
                max_rows: 5,
                ..LayoutOptions::default()
            },
            visible: false,
            log,
            out_dir: args.out_dir.clone(),
            png: args.png,
            size: args.size,
            next_id: 1,
            last_hash: None,
            model,
            save: None,
            screen: None,
            screen_key: None,
            recognised: None,
            state_sig: None,
            pending: None,
            defer_log: false,
            cache: std::collections::HashMap::new(),
            pre_tx,
            pre_rx,
            last_hp_advice: Instant::now(),
            actor_streak: (None, 0),
            portraits: screen::PortraitBook::default(),
            last_portrait: None,
            actor_source: "none",
            logged_actor: None,
            stable_actor: None,
            dump_every: args.dump_frames,
            dump_count: 0,
            dumped: 0,
            profile: args
                .save_dir
                .as_deref()
                .and_then(|d| d.file_name())
                .and_then(|n| n.to_str())
                .and_then(dd_save::ProfileId::from_dir_name)
                .map(|p| p.0),
            last_heartbeat: None,
            agree: None,
            battle_seen_ms: None,
            non_combat_since: None,
            started_ms: unix_ms(),
            started_at: Instant::now(),
            combat_streak: 0,
            first_party: None,
            first_party_sig: None,
            last_streak_sig: None,
            last_streak_reading: None,
            party_stable_streak: 0,
            slot_root: args.save_dir.as_deref().and_then(detected_slot_root),
            first_battle_ms: None,
            walk: dd_app::walk::WalkState::new(args.save_dir.clone()),
            popup: dd_app::popup::PopupTracker::default(),
            popup_chain: dd_app::popup::PopupChain::default(),
            popup_first_start: args.popup_first_start,
            first_start_latch: dd_app::popup::POPUP_FIRST_START_LATCH,
            first_start: dd_app::popup::FirstStartAnchor::default(),
            start: dd_app::start::StartConsent::default(),
            f10_listening: false,
            f10_press_pending: None,
            f10_cancel_pending: false,
            stop_path: dd_app::start::stop_file_path(),
            foreground: None,
            combat_badge_since: None,
            auto_first_click: args.auto_first_click,
            act_requested_live: args.act.mode == ActMode::Live,
            f10_popup_latch: dd_app::start::POPUP_F10_ANCHOR_LATCH,
            game_identity: None,
            popup_display: dd_app::popup::PopupDisplay::default(),
            presented_badges: Vec::new(),
            popup_view: false,
            act: None,
            first_click_verdict: None,
            popup_verdict: None,
            na_view: false,
            unknown_since: None,
            box_view: None,
            box_clock: dd_app::hudbox::BoxClock::default(),
            box_drawn: None,
        })
    }

    /// A new save: logs how the last screen reading compares with it
    /// (ground truth), then advises from it (with the last screen reading,
    /// if any). Returns true when the HUD changed.
    fn on_snapshot(&mut self, w: live::WatchedSnapshot) -> bool {
        let hash = live::state_hash(&w.snapshot);
        if self.last_hash == Some(hash) {
            return false;
        }
        self.last_hash = Some(hash);
        if let Some((r, at)) = &self.screen
            && w.snapshot.is_live()
            && r.context == screen::Context::Combat
        {
            let check = live::screen_vs_save(self.content.as_ref(), &w.snapshot, r);
            let line = check.to_json(unix_ms(), Some(at.elapsed().as_millis()));
            if let Err(e) = writeln!(self.log, "{line}").and_then(|()| self.log.flush()) {
                eprintln!("warning: advice log: {e}");
            }
        }
        self.save = Some(w);
        self.cache.clear();
        let changed = self.advise(Vec::new(), Instant::now());
        self.precompute();
        changed
    }

    /// Advice for every hero as the next actor, from the new save and the
    /// last screen HP, computed while the current action still animates, so
    /// the answer is ready the moment the screen shows who acts next
    /// (latency goal; the HUD then only looks it up).
    fn precompute(&mut self) {
        let Some(w) = &self.save else { return };
        if !w.snapshot.is_live() {
            return;
        }
        let save_hash = live::state_hash(&w.snapshot);
        let base = self
            .screen
            .as_ref()
            .filter(|(r, _)| r.context == screen::Context::Combat)
            .map(|(r, _)| *r);
        let Some(base) = base else { return };
        // Every possible next actor, with no skill and with each skill
        // selected (the click step changes the badges).
        let mut reads = Vec::new();
        for rank in 1..=w.snapshot.heroes.len().min(4) as u8 {
            for sel in [None, Some(1), Some(2), Some(3), Some(4)] {
                let mut r = base;
                r.acting_hero_rank = Some(rank);
                r.selected_slot = sel;
                r.selection_unknown = false;
                if !self.cache.contains_key(&(save_hash, Some(r.key()))) {
                    reads.push(r);
                }
            }
        }
        if reads.is_empty() || self.cache.len() >= 128 {
            return;
        }
        // Computed on a worker thread (review follow-up: never on the
        // overlay's UI thread); results are picked up by `drain_precomputed`.
        let _ = self.pre_tx.send(PrecomputeJob {
            save_hash,
            snapshot: w.snapshot.clone(),
            reads,
            opts: self.opts,
        });
    }

    /// A new screen reading (only kept when its coarse key changed).
    /// Combines the two screen signals for the acting hero (the debounced
    /// bracket in `r`, and the skill-bar portrait matched against
    /// portraits learned this run) with the save, and returns the rank to
    /// use (`None` = unsure: the save decides) and the source name.
    ///
    /// * Learning: when the bracket and the save's next actor name the same
    ///   hero and the portrait is stable, the portrait is learned for that
    ///   hero (two independent signals agree).
    /// * A hero the save says has just acted is treated as stale (the
    ///   screen still shows them during the animation): unsure.
    /// * Bracket and portrait disagree: unsure.
    #[cfg_attr(not(any(windows, feature = "win32-typecheck")), allow(dead_code))]
    fn decide_actor(&mut self, r: &ScreenRead) -> (Option<u8>, &'static str) {
        let live_slot = self.slot_live(r.context == screen::Context::Combat);
        let Some(w) = &self.save else {
            return (None, "no_save");
        };
        let snap = &w.snapshot;
        let party: Vec<i32> = snap.heroes.iter().take(4).map(|h| h.guid).collect();
        let rank_of = |g: i32| party.iter().position(|&x| x == g).map(|i| i as u8 + 1);
        // Portrait stability (2 consecutive close reads).
        let stable_portrait = match (r.portrait, self.last_portrait) {
            (Some(p), Some(q)) => (screen::portrait_distance(&p, &q) <= 6.0).then_some(p),
            _ => None,
        };
        self.last_portrait = r.portrait;
        let save_next = match live::next_actor(snap) {
            Ok(live::NextActor::Hero { guid, .. }) => Some(guid),
            _ => None,
        };
        let just_acted = (snap.before_turn_save == Some(false))
            .then_some(snap.current_turn)
            .flatten()
            .and_then(|t| snap.initiative_by_value().get(t as usize).map(|s| s.unit))
            .and_then(|u| match u {
                dd_save::views::UnitKey::Hero(g) => Some(g),
                dd_save::views::UnitKey::Enemy(_) => None,
            });
        let bracket = r.acting_hero_rank;
        // Learn only while the battle on screen is provably this slot's
        // (review P15-B3: a battle in another profile must not teach a
        // portrait under this slot's hero).
        if live_slot
            && let (Some(p), Some(b), Some(g)) = (stable_portrait, bracket, save_next)
            && rank_of(g) == Some(b)
        {
            self.portraits.learn(g, p);
        }
        let by_portrait = stable_portrait
            .and_then(|p| self.portraits.identify(&p))
            .and_then(rank_of);
        let (pick, source) = match (by_portrait, bracket) {
            (Some(p), Some(b)) if p == b => (Some(p), "portrait+bracket"),
            (Some(_), Some(_)) => (None, "unsure_conflict"),
            (Some(p), None) => (Some(p), "portrait"),
            (None, Some(b)) => (Some(b), "bracket"),
            (None, None) => (None, "none"),
        };
        match pick {
            Some(rk) if just_acted.and_then(rank_of) == Some(rk) => (None, "unsure_stale"),
            other => (other, source),
        }
    }

    /// Every 2 s a `heartbeat` line: this live session's spare slot and the
    /// screen context it last read (`none` when no reading in the last 2 s).
    /// The PC input helpers refuse any input unless a heartbeat of at most
    /// 5 s names a spare slot and a battle or dungeon screen (review P15-B3:
    /// never input on the title or profile screen).
    fn heartbeat(&mut self) -> bool {
        if self
            .last_heartbeat
            .is_some_and(|t| t.elapsed() < Duration::from_secs(2))
        {
            return false;
        }
        self.last_heartbeat = Some(Instant::now());
        let now = unix_ms();
        let screen = self.screen_context();
        let slot_live = self.slot_live(screen == "combat");
        if slot_live {
            self.walk.note_slot_live(now);
        }
        self.walk.tracker.update(screen, now);
        self.popup.update(screen, now);
        let identity = self
            .game_identity
            .filter(|(_, at)| at.elapsed() < Duration::from_secs(3))
            .map(|(id, _)| id);
        self.popup_chain.update(&dd_app::popup::ChainInput {
            now_ms: now,
            screen,
            slot_live,
            agree_fresh: self.agree.is_some_and(|(a, at)| {
                a && at.elapsed().as_millis() <= dd_app::popup::POPUP_AGREE_MAX_MS
            }),
            identity,
        });
        // D-076: the process_save anchor (default off). The other-slot
        // listing (names and times only, D-064 module) runs only when the
        // flag is on, a popup is on screen and there is no battle anchor.
        let fs_button = self
            .screen
            .as_ref()
            .filter(|(_, at)| at.elapsed() < Duration::from_secs(2))
            .and_then(|(r, _)| r.popup_button);
        let fs_effective = self.popup_first_start && self.first_start_latch;
        let fs_listing = dd_app::popup::first_start_listing_allowed(
            fs_effective,
            screen == "popup",
            self.popup_chain.anchor_ms().is_some(),
            now,
        );
        let fs_quiet = fs_listing
            && identity.is_some_and(|(_, created)| {
                self.slot_root.as_deref().is_some_and(|root| {
                    dd_app::slot_quiet::other_slots_quiet(root, "profile_1", u128::from(created))
                })
            });
        self.first_start.update(&dd_app::popup::FirstStartInput {
            enabled: fs_effective,
            now_ms: now,
            screen,
            button: fs_button,
            sig: self.state_sig.map(|(s, _)| s),
            identity,
            battle_anchor: self.popup_chain.anchor_ms().is_some(),
            profile: self.profile,
            raid_mtime_ms: self.save.as_ref().and_then(|w| w.raid_mtime_ms),
            slot_root_detected: self.slot_root.is_some(),
            others_quiet_since_game_start: fs_quiet,
        });
        let agree = self.agree.map(|(a, at)| (a, at.elapsed().as_millis()));
        let raid_mtime = self.save.as_ref().and_then(|w| w.raid_mtime_ms);
        self.combat_streak = if screen == "combat" {
            self.combat_streak.saturating_add(1)
        } else {
            0
        };
        let party_ok = self
            .first_party
            .is_some_and(|(ok, at)| ok && at.elapsed() < Duration::from_secs(10));
        let reading_at = self.first_party.map(|(_, at)| at);
        let new_reading = reading_at.is_some() && reading_at != self.last_streak_reading;
        self.last_streak_reading = reading_at;
        self.party_stable_streak = next_party_streak(
            self.party_stable_streak,
            party_ok,
            new_reading,
            self.first_party_sig.as_deref(),
            self.last_streak_sig.as_deref(),
        );
        self.last_streak_sig = self.first_party_sig.clone();
        let d064_blockers = first_click_blockers(&FirstClick {
            now_ms: now,
            uptime_ms: self.started_at.elapsed().as_millis(),
            profile: self.profile,
            combat_streak: self.combat_streak,
            party_matches: party_ok,
            party_stable_streak: self.party_stable_streak,
            watched_slot_idle: self.slot_root.as_deref().is_some_and(|root| {
                dd_app::slot_quiet::watched_slot_idle(&root.join("profile_1"), self.started_ms)
            }),
            save_in_battle: self.save.as_ref().is_some_and(|w| w.snapshot.is_live()),
            raid_mtime_ms: raid_mtime,
            slot_root_detected: self.slot_root.is_some(),
            other_slots_quiet: self
                .slot_root
                .as_deref()
                .is_some_and(|root| other_slots_quiet_before_expiry(root, self.started_ms, now)),
            battle_seen_ms: self.battle_seen_ms,
            first_battle_ms: self.first_battle_ms,
        });
        // D-073 (proposed): the popup-dismiss fields. The button comes
        // from the fresh screen reading, its position and verified flag
        // from the clickable registry (never from the helper).
        let pbtn = self
            .screen
            .as_ref()
            .filter(|(_, at)| at.elapsed() < Duration::from_secs(2))
            .and_then(|(r, _)| r.popup_button);
        let target = pbtn.and_then(|b| {
            let id = match b {
                screen::PopupButton::Close => dd_ui::AnchorId::PopupDismissClose,
                screen::PopupButton::BottomCentre => dd_ui::AnchorId::PopupDismissContinue,
            };
            dd_ui::clickables::popup_dismiss_targets()
                .into_iter()
                .find(|k| k.id == id)
        });
        let popup_badge_ms = self
            .popup_display
            .badge_since
            .filter(|_| self.visible && self.popup_view && screen == "popup")
            .map(|t| t.elapsed().as_millis());
        // D-081: the F10 consent (the press itself came from the key hook
        // on the overlay thread). Computed before the anchors below.
        self.update_f10(
            now,
            screen,
            identity,
            pbtn,
            target.is_some_and(|k| k.verified),
            popup_badge_ms,
            d064_blockers.is_empty(),
        );
        let f10_popup = self.start.popup_anchor(self.f10_popup_latch).copied();
        // F10 requirement of the first combat click (D-081; default on).
        let blockers = first_click_blockers_with_f10(
            d064_blockers.clone(),
            !self.auto_first_click,
            self.start
                .grant_of(dd_app::start::StartKind::Combat)
                .is_some(),
        );
        let first_click_ok = blockers.is_empty();
        // The Actuator wiring (when live) is the one clicker: it keeps the
        // real verdict for its own run gate and tells the PC helpers that
        // they must not click (`act_live`), so two clickers never act.
        self.first_click_verdict = Some((first_click_ok, Instant::now()));
        let act_live = self.act_live();
        let (first_click_ok, blockers) = if act_live {
            let mut b = blockers;
            b.push("act_live");
            (false, b)
        } else {
            (first_click_ok, blockers)
        };
        // The battle anchor wins; an F10 grant (D-081) is next; the
        // process_save anchor (D-076) exists only without either (the
        // first-start tracker is blind to them).
        let (anchor_kind, anchor_ms, episode_ok, anchor_identity) =
            if let Some(a) = self.popup_chain.anchor_ms() {
                (
                    Some(dd_app::popup::AnchorKind::Battle),
                    Some(a),
                    self.popup_chain.episode_ok(),
                    self.popup_chain.identity(),
                )
            } else if let Some(g) = f10_popup {
                (
                    Some(dd_app::popup::AnchorKind::F10Start),
                    Some(g.press_ms),
                    true,
                    g.identity(),
                )
            } else if let Some(a) = self.first_start.anchor_ms() {
                (
                    Some(dd_app::popup::AnchorKind::ProcessSave),
                    Some(a),
                    true,
                    self.first_start.identity(),
                )
            } else {
                (None, None, false, None)
            };
        let pblock = dd_app::popup::popup_dismiss_blockers(&dd_app::popup::PopupGate {
            now_ms: now,
            uptime_ms: self.started_at.elapsed().as_millis(),
            profile: self.profile,
            screen_is_popup: screen == "popup",
            button_known: target.is_some(),
            button_verified: target.is_some_and(|k| k.verified),
            streak: self.popup.streak(),
            anchor_kind,
            anchor_ms,
            episode_ok,
            identity_ok: identity.is_some() && identity == anchor_identity,
            raid_present: raid_mtime.is_some(),
            slot_root_detected: self.slot_root.is_some(),
            other_slots_quiet: self
                .slot_root
                .as_deref()
                .is_some_and(|root| other_slots_quiet_before_expiry(root, self.started_ms, now)),
            badge_shown_ms: self
                .popup_display
                .badge_since
                .filter(|_| self.visible && self.popup_view && screen == "popup")
                .map(|t| t.elapsed().as_millis()),
        });
        self.popup_verdict = pblock
            .is_empty()
            .then_some(anchor_ms)
            .flatten()
            .map(|a| (a, Instant::now()));
        let pblock = if act_live {
            let mut b = pblock;
            b.push("act_live");
            b
        } else {
            pblock
        };
        let fs_quiet_since = identity.filter(|_| fs_quiet).map(|(_, c)| c);
        let popup_fields = format!(
            ",\"popup_dismiss_ok\":{},\"popup_anchor_ms\":{},\"popup_anchor_kind\":{},\"popup_episode_ok\":{},\"popup_game_pid\":{},\"popup_game_start_ms\":{},\"popup_blockers\":[{}],\"popup_badge_ms\":{},\"popup_streak\":{},\"popup_since_ms\":{},\"popup_button\":{},\"popup_first_start_enabled\":{},\"popup_first_start_stable\":{},\"popup_first_start_quiet_since_ms\":{},\"popup_first_start_blockers\":[{}]",
            pblock.is_empty(),
            anchor_ms.map_or("null".into(), |v| v.to_string()),
            anchor_kind.map_or("null".into(), |k| format!("\"{}\"", k.name())),
            episode_ok,
            anchor_identity.map_or("null".into(), |(p, _)| p.to_string()),
            anchor_identity.map_or("null".into(), |(_, t)| t.to_string()),
            pblock
                .iter()
                .map(|b| format!("\"{b}\""))
                .collect::<Vec<_>>()
                .join(","),
            popup_badge_ms.map_or("null".into(), |v| v.to_string()),
            self.popup.streak(),
            self.popup
                .since_ms()
                .map_or("null".into(), |v| v.to_string()),
            target.map_or("null".into(), |k| format!(
                "{{\"name\":\"{}\",\"x\":{},\"y\":{},\"verified\":{}}}",
                k.name, k.cx as i32, k.cy as i32, k.verified
            )),
            fs_effective,
            self.first_start.stable(),
            fs_quiet_since.map_or("null".into(), |v| v.to_string()),
            self.first_start
                .blockers()
                .iter()
                .map(|b| format!("\"{b}\""))
                .collect::<Vec<_>>()
                .join(","),
        );
        let line = heartbeat_line(
            now,
            self.profile,
            screen,
            slot_live,
            agree,
            raid_mtime,
            self.visible,
            act_live,
        );
        // D-064 fields appended to the same line, then D-066's.
        let line = format!(
            "{},\"first_click_ok\":{first_click_ok},\"first_click_blockers\":[{}],\"battle_seen_ms\":{},\"state_sig\":{},\"state_sig_since_ms\":{}}}",
            line.trim_end_matches('}'),
            blockers
                .iter()
                .map(|b| format!("\"{b}\""))
                .collect::<Vec<_>>()
                .join(","),
            self.first_battle_ms
                .map_or("null".into(), |v| v.to_string()),
            self.state_sig
                .map_or("null".into(), |(s, _)| format!("\"{s:016x}\"")),
            self.state_sig.map_or("null".into(), |(_, t)| t.to_string())
        );
        // Dungeon walking fields (closed while the targets are unverified).
        let walk_fields = self.walk.heartbeat_json(&dd_app::walk::WalkCtx {
            now_ms: now,
            uptime_ms: self.started_at.elapsed().as_millis(),
            profile: self.profile,
            screen_is_dungeon: screen == "dungeon_explore",
            slot_root_detected: self.slot_root.is_some(),
            other_slots_quiet: self
                .slot_root
                .as_deref()
                .is_some_and(|root| other_slots_quiet_before_expiry(root, self.started_ms, now)),
            act_live,
        });
        let line = append_json_fields(&line, &walk_fields);
        let line = append_json_fields(&line, &popup_fields);
        let f10_fields = self.f10_fields();
        let line = append_json_fields(&line, &f10_fields);
        let box_fields = self.box_fields(act_live);
        let line = append_json_fields(&line, &box_fields);
        if let Err(e) = writeln!(self.log, "{line}").and_then(|()| self.log.flush()) {
            eprintln!("warning: advice log: {e}");
        }
        self.apply_f10_note(now, screen)
    }

    /// `--act` was given (for the whole process lifetime) or the controller
    /// installed is live (not dry-run).
    fn act_live(&self) -> bool {
        self.act_requested_live || self.act.as_ref().is_some_and(|a| a.mode() == ActMode::Live)
    }

    #[cfg_attr(not(any(windows, feature = "win32-typecheck")), allow(dead_code))]
    fn set_act(&mut self, act: ActController) {
        self.act = Some(act);
    }

    fn act_note_screen(&mut self, r: &ScreenRead, at: Instant) {
        if let Some(act) = self.act.as_mut() {
            act.note_screen(Some((r.context, r.popup_button, at)));
        }
    }

    /// The decision the combat HUD shows becomes the Actuator's offer.
    fn act_offer_combat(&mut self, rec: &AdviceRecord, read: Option<&ScreenRead>) {
        if let Some(act) = self.act.as_mut() {
            match actwire::combat_input(rec, read) {
                Some(input) => act.offer(input),
                None => act.offer_none(None),
            }
        }
    }

    fn act_offer_popup(&mut self, button: Option<screen::PopupButton>) {
        if let Some(act) = self.act.as_mut() {
            match actwire::popup_input(button) {
                Some(input) => act.offer(input),
                None => act.offer_none(None),
            }
        }
    }

    /// A planner screen: the router has nothing to read from (the reader
    /// fills none of the planner's fields today), so the HUD says why.
    fn act_offer_planner(&mut self, screen: dd_core::Screen) {
        if let Some(act) = self.act.as_mut() {
            match actwire::planner_input(screen, None, None, &[], &[]) {
                Ok(input) => act.offer(input),
                Err(wait) => act.offer_none(Some(
                    dd_ui::Message::new("act-refused-planner-unread").arg("why", wait.0),
                )),
            }
        }
    }

    fn act_offer_none(&mut self, status: Option<dd_ui::Message>) {
        if let Some(act) = self.act.as_mut() {
            act.offer_none(status);
        }
    }

    /// A hardware confirm gesture from the safety service.
    #[cfg_attr(not(any(windows, feature = "win32-typecheck")), allow(dead_code))]
    fn act_gesture(&mut self, g: dd_ui::control::UserGesture) {
        if let Some(act) = self.act.as_mut() {
            act.on_gesture(g);
        }
    }

    /// One poll of the Actuator wiring: the run gate's facts, then the
    /// controller's tick, then the HUD lines. Returns true when the HUD
    /// lines changed.
    #[cfg_attr(not(any(windows, feature = "win32-typecheck")), allow(dead_code))]
    fn act_tick(&mut self, service_alive: bool) -> bool {
        if self.act.is_none() {
            return false;
        }
        let fresh = |at: Instant, secs: u64| at.elapsed() < Duration::from_secs(secs);
        let run = actwire::RunGate {
            first_click_ok: self
                .first_click_verdict
                .is_some_and(|(ok, at)| ok && fresh(at, 5)),
            popup_anchor: self
                .popup_verdict
                .filter(|(_, at)| fresh(*at, 5))
                .map(|(a, _)| a),
            identity: self
                .game_identity
                .filter(|(_, at)| fresh(*at, 3))
                .map(|(id, _)| id),
            party_ok: self.first_party.is_some_and(|(ok, at)| ok && fresh(at, 10)),
            hud_visible: self.visible,
            service_alive,
        };
        if let Some(act) = self.act.as_mut() {
            act.tick(&run);
        }
        self.apply_act_note()
    }

    /// Puts the Actuator wiring's lines at the top of the panel's notes
    /// (like the F10 line). Returns true when they changed.
    fn apply_act_note(&mut self) -> bool {
        let want: Vec<dd_ui::Message> = self.act.as_ref().map(|a| a.notes()).unwrap_or_default();
        let is_act = |m: &dd_ui::Message| m.key.starts_with("act-");
        let same = {
            let have: Vec<&dd_ui::Message> =
                self.model.notes.iter().filter(|m| is_act(m)).collect();
            have.len() == want.len() && have.iter().zip(&want).all(|(a, b)| *a == b)
        };
        if same {
            return false;
        }
        self.model.notes.retain(|m| !is_act(m));
        for (i, m) in want.into_iter().enumerate() {
            self.model.notes.insert(i, m);
        }
        true
    }

    /// D-081 review A1: the F10 status line of the combat panel (popups draw
    /// no panel). `f10-ready` names the watched slot and appears only when
    /// nothing blocks a press, `f10-granted` while a grant lives,
    /// `f10-refused-<reason>` for 10 s after a refused press. Returns true
    /// when the note changed (the HUD must be drawn again).
    fn apply_f10_note(&mut self, now: u128, screen: &str) -> bool {
        let slot = self.profile.map(|p| format!("profile_{p}"));
        let want: Option<dd_ui::Message> = if !self.f10_listening
            || self.auto_first_click
            || !(self.visible && !self.popup_view && screen == "combat")
        {
            None
        } else if self.start.grant().is_some() {
            Some(dd_ui::Message::new("f10-granted"))
        } else if let (Some(p), Some(reason)) = (
            self.start.last_press_ms(),
            self.start.last_refusal().first(),
        ) && now.saturating_sub(p) < 10_000
        {
            Some(dd_ui::Message::new(dd_app::start::reason_key(reason)))
        } else if self.start.blockers().is_empty() {
            slot.map(|s| dd_ui::Message::new("f10-ready").arg("slot", s))
        } else {
            None
        };
        let is_f10 = |m: &dd_ui::Message| m.key.starts_with("f10-");
        let have: Option<&dd_ui::Message> = self.model.notes.iter().find(|m| is_f10(m));
        if have == want.as_ref() {
            return false;
        }
        self.model.notes.retain(|m| !is_f10(m));
        if let Some(m) = want {
            self.model.notes.insert(0, m);
        }
        true
    }

    /// D-066: updates the state signature (the selected skill and the
    /// right-hand panel are left out: a selection or info click changes
    /// them but not the battle).
    #[cfg_attr(not(any(windows, feature = "win32-typecheck")), allow(dead_code))]
    fn track_state_sig(&mut self, key: &screen::ScreenKey, now: u128) {
        let save = self.save.as_ref().map(|w| live::state_hash(&w.snapshot));
        self.state_sig = Some(next_state_sig(self.state_sig, state_sig(key, save), now));
    }

    /// [`slot_live_in_combat`] for the current save and battle.
    fn slot_live(&self, combat_on_screen: bool) -> bool {
        let Some(w) = &self.save else { return false };
        slot_live_in_combat(
            combat_on_screen,
            w.snapshot.is_live(),
            w.raid_mtime_ms,
            self.battle_seen_ms,
        )
    }

    /// Tracks when the screen first showed the current battle.
    #[cfg_attr(not(any(windows, feature = "win32-typecheck")), allow(dead_code))]
    fn track_battle(&mut self, r: &ScreenRead) {
        if r.context == screen::Context::Combat {
            self.non_combat_since = None;
            if self.battle_seen_ms.is_none() {
                let now = unix_ms();
                self.battle_seen_ms = Some(now);
                self.first_battle_ms.get_or_insert(now);
            }
        } else {
            let since = *self.non_combat_since.get_or_insert_with(Instant::now);
            if since.elapsed() > Duration::from_secs(3) {
                self.battle_seen_ms = None;
            }
        }
    }

    /// Screen-vs-save party check for the heartbeat's `agree`.
    #[cfg_attr(not(any(windows, feature = "win32-typecheck")), allow(dead_code))]
    fn check_party(&mut self, r: &ScreenRead) {
        // Battles only (review P15: the dungeon screen has no signal tied
        // to the watched save strong enough; fail closed).
        let combat = r.context == screen::Context::Combat;
        if !combat {
            self.agree = Some((false, Instant::now()));
            return;
        }
        let Some(w) = &self.save else {
            self.agree = Some((false, Instant::now()));
            return;
        };
        let snap = &w.snapshot;
        let check = live::screen_vs_save(self.content.as_ref(), snap, r);
        let hero_hp: Vec<(f32, f32)> = check
            .hp
            .iter()
            .filter(|(u, _, _)| u.starts_with("hero_"))
            .map(|(_, a, b)| (*a, *b))
            .collect();
        let bars = r.hero_hp.iter().filter(|h| h.is_some()).count();
        let portrait_ok = match (r.portrait, r.acting_hero_rank) {
            (Some(p), Some(rank)) => Some(
                self.portraits
                    .identify(&p)
                    .and_then(|g| snap.heroes.iter().take(4).position(|h| h.guid == g))
                    .is_some_and(|i| i as u8 + 1 == rank),
            ),
            _ => None,
        };
        let ok = party_agrees(bars, snap.heroes.len(), &hero_hp, combat, portrait_ok);
        self.agree = Some((ok, Instant::now()));
        // D-064: the stricter check for the first click of a battle, with
        // no learned portrait: hero count, HP within 0.10 each, and the
        // acting hero on screen is the one the save's battle record names.
        let save_actor = match live::next_actor(snap) {
            Ok(live::NextActor::Hero { party_index, .. }) => u8::try_from(party_index + 1).ok(),
            _ => None,
        };
        let first = first_party_matches(
            bars,
            snap.heroes.len(),
            &hero_hp,
            r.acting_hero_rank,
            save_actor,
        );
        self.first_party = Some((first, Instant::now()));
        let mut sig: Vec<i32> = hero_hp
            .iter()
            .map(|(a, _)| (a * 100.0).round() as i32)
            .collect();
        sig.push(r.acting_hero_rank.map_or(-1, i32::from));
        self.first_party_sig = Some(sig);
    }

    fn screen_context(&self) -> &'static str {
        self.screen
            .as_ref()
            .filter(|(_, at)| at.elapsed() < Duration::from_secs(2))
            .map_or("none", |(r, _)| r.context.name())
    }

    /// Saves the captured frame when frame dumps are on (BGRA in, PNG out).
    #[cfg_attr(not(any(windows, feature = "win32-typecheck")), allow(dead_code))]
    fn maybe_dump(&mut self, bgra: &[u8], w: u32, h: u32, read: &ScreenRead) {
        if self.dump_every == 0 || self.dumped >= MAX_DUMP_FRAMES {
            return;
        }
        if w > 3840 || h > 2160 {
            return;
        }
        self.dump_count += 1;
        if !self.dump_count.is_multiple_of(self.dump_every) {
            return;
        }
        let mut rgba = bgra.to_vec();
        for p in rgba.as_chunks_mut::<4>().0 {
            p.swap(0, 2);
            p[3] = 255;
        }
        let dir = self.out_dir.join("capture");
        let _ = std::fs::create_dir_all(&dir);
        if let Some(pm) = tiny_skia_from(rgba, w, h) {
            let name = format!(
                "{}-a{}-s{}.png",
                unix_ms(),
                read.acting_hero_rank.unwrap_or(0),
                read.selected_slot.unwrap_or(0)
            );
            if pm.save_png(dir.join(name)).is_ok() {
                self.dumped += 1;
                if self.dumped == MAX_DUMP_FRAMES {
                    eprintln!("frame dump limit ({MAX_DUMP_FRAMES}) reached; no more frames saved");
                }
            }
        }
    }

    #[cfg_attr(not(any(windows, feature = "win32-typecheck")), allow(dead_code))]
    fn on_screen(
        &mut self,
        r: ScreenRead,
        started: Instant,
        timings: Vec<(&'static str, f32)>,
    ) -> bool {
        // The acting-hero bracket flickers between heroes in some frames
        // (play-test 2026-12-12: ranks 2 and 3 alternated every ~170 ms
        // for 40 s while a third hero was acting). Only an actor seen in
        // 3 consecutive reads is used; until then the screen gives no
        // actor and the save decides.
        self.act_note_screen(&r, started);
        self.track_battle(&r);
        self.check_party(&r);
        let mut r = r;
        if r.acting_hero_rank == self.actor_streak.0 {
            self.actor_streak.1 = self.actor_streak.1.saturating_add(1);
        } else {
            self.actor_streak = (r.acting_hero_rank, 1);
        }
        if self.actor_streak.1 < 3 {
            r.acting_hero_rank = self.stable_actor;
        } else {
            self.stable_actor = r.acting_hero_rank;
        }
        let raw_bracket = r.acting_hero_rank;
        let (actor, source) = self.decide_actor(&r);
        // Timeline of the screen's actor decision (for latency analysis:
        // when did the screen first know the next hero).
        if (actor, source) != (self.logged_actor, self.actor_source) {
            let guid = actor.and_then(|rk| {
                self.save
                    .as_ref()?
                    .snapshot
                    .heroes
                    .get(rk as usize - 1)
                    .map(|h| h.guid)
            });
            let line = format!(
                "{{\"kind\":\"screen_actor\",\"unix_ms\":{},\"rank\":{},\"guid\":{},\"source\":\"{source}\",\"bracket_debounced\":{},\"portraits_learned\":{}}}",
                unix_ms(),
                actor.map_or("null".into(), |v| v.to_string()),
                guid.map_or("null".into(), |v| v.to_string()),
                raw_bracket.map_or("null".into(), |v| v.to_string()),
                self.portraits.len()
            );
            let _ = writeln!(self.log, "{line}");
            self.logged_actor = actor;
        }
        r.acting_hero_rank = actor;
        self.actor_source = source;
        let key = r.key();
        self.track_state_sig(&key, unix_ms());
        // A screen the reader does not recognise (town, prep, camp, menus,
        // loading): the overlay is hidden at first (animations flicker
        // through "unknown"), and once the reading has been steady for
        // `UNKNOWN_BOX_AFTER` it shows the n/a box that says no click is
        // ranked here. Leaving "unknown" drops that box.
        let unknown = r.context == screen::Context::Unknown;
        if !unknown {
            self.unknown_since = None;
            if std::mem::take(&mut self.na_view) {
                self.visible = false;
            }
        }
        // Dungeon walking: the map is on screen, no battle. The plan comes
        // from the map and raid saves; the box shows every candidate with
        // its percent, or the named reason when there is no plan.
        if r.context == screen::Context::DungeonExplore {
            self.popup_view = false;
            self.popup_display.clear();
            self.screen_key = Some(key);
            self.screen = Some((r, started));
            self.act_offer_planner(dd_core::Screen::DungeonExplore);
            match self.walk.on_dungeon_frame(unix_ms()) {
                dd_app::walk::WalkFrame::Unchanged => {
                    // Nothing new to compute, but the overlay must really
                    // be showing the walk box (a save arriving meanwhile
                    // must not have replaced it).
                    return !std::mem::replace(&mut self.visible, true);
                }
                dd_app::walk::WalkFrame::Show(b) => {
                    let (model, line) = *b;
                    self.model = model;
                    self.visible = true;
                    let _ = writeln!(self.log, "{line}");
                }
            }
            return true;
        }
        self.walk.clear();
        if unknown {
            let since = *self.unknown_since.get_or_insert_with(Instant::now);
            if !self.na_view && since.elapsed() >= UNKNOWN_BOX_AFTER {
                self.popup_view = false;
                self.popup_display.clear();
                self.screen_key = Some(key);
                self.screen = Some((r, started));
                self.model = dd_app::hudbox::not_recognised_model();
                self.na_view = true;
                self.visible = true;
                let _ = writeln!(
                    self.log,
                    "{{\"kind\":\"screen_na\",\"unix_ms\":{},\"none\":\"screen_not_recognised\"}}",
                    unix_ms()
                );
                return true;
            }
            if self.na_view {
                // Still unrecognised and already showing the box.
                self.screen = Some((r, started));
                return false;
            }
        }
        if self.screen_key == Some(key) {
            if let Some(s) = &mut self.screen {
                s.1 = started;
            }
            return false;
        }
        // D-073 (proposed): a modal popup. No combat panel; one badge on
        // its single known dismiss button (100 %: the only sensible click).
        if r.context == screen::Context::Popup {
            self.last_hp_advice = Instant::now();
            self.screen_key = Some(key);
            self.screen = Some((r, started));
            self.model = dd_app::advice::popup_model(r.popup_button);
            self.popup_view = true;
            self.visible = true;
            self.act_offer_popup(r.popup_button);
            // One log line per change of the button (L6), not per frame.
            if self.popup_display.on_read(r.popup_button) {
                let line = format!(
                    "{{\"kind\":\"popup\",\"unix_ms\":{},\"button\":{},\"advice\":{}}}",
                    unix_ms(),
                    r.popup_button
                        .map_or("null".into(), |b| format!("\"{b:?}\"")),
                    // The value on the badge (probability that this is the
                    // button to press now).
                    self.model
                        .badges
                        .as_ref()
                        .and_then(|b| b.first())
                        .and_then(|h| h.prob)
                        .map_or("null".into(), |p| format!("{p:.2}"))
                );
                let _ = writeln!(self.log, "{line}");
            }
            return true;
        }
        self.popup_view = false;
        self.popup_display.clear();
        // Only HP bars moved (animations, hit flashes): re-advise at most
        // once a second; a new actor, selected skill or context is
        // advised at once (log volume and CPU, play-test).
        let structural =
            |k: &screen::ScreenKey| (k.0, k.3, k.4, k.1.map(|v| v != 255), k.2.map(|v| v != 255));
        if let Some(old) = self.screen_key
            && structural(&old) == structural(&key)
            && self.last_hp_advice.elapsed() < Duration::from_secs(1)
        {
            if let Some(s) = &mut self.screen {
                s.1 = started;
            }
            return false;
        }
        self.last_hp_advice = Instant::now();
        self.screen_key = Some(key);
        self.screen = Some((r, started));
        if r.context != screen::Context::Combat {
            // A popup, the dungeon or a menu covers the battle: the badges
            // would point at the wrong things, so the panel goes away until
            // the battle screen is back (play-test: badges over a tip).
            let was = self.visible;
            self.visible = false;
            self.act_offer_none(None);
            return was;
        }
        if self.save.is_none() {
            self.act_offer_none(None);
            return false;
        }
        self.advise(timings, started)
    }

    fn advise(&mut self, timings: Vec<(&'static str, f32)>, started: Instant) -> bool {
        let Some(w) = &self.save else {
            return false;
        };
        let screen = self
            .screen
            .as_ref()
            .filter(|(_, at)| at.elapsed() < Duration::from_secs(2))
            .map(|(r, _)| *r);
        let t = Instant::now();
        let save_hash = live::state_hash(&w.snapshot);
        // Pick up advice the precompute worker finished meanwhile.
        while let Ok((k, v)) = self.pre_rx.try_recv() {
            if self.cache.len() < 128 && k.0 == save_hash {
                self.cache.insert(k, v);
            }
        }
        let key = (save_hash, screen.map(|r| r.key()));
        let (model, mut rec, hit) = match self.cache.get(&key) {
            Some((m, r)) => (m.clone(), r.clone(), true),
            None => {
                let (m, r) = live::advise_live(
                    &self.brain,
                    self.content.as_ref(),
                    &w.snapshot,
                    screen.as_ref(),
                    self.opts,
                );
                (m, r, false)
            }
        };
        rec.decision_id = self.next_id;
        self.next_id += 1;
        rec.unix_ms = unix_ms();
        rec.raid_mtime_ms = w.raid_mtime_ms;
        rec.latency = timings;
        rec.latency
            .push(("advise", t.elapsed().as_secs_f32() * 1000.0));
        rec.precomputed = hit;
        rec.actor_source = if screen.is_some() {
            self.actor_source
        } else {
            "save"
        };
        rec.portraits_learned = self.portraits.len();
        // With a recent screen reading, the panel shows only while the
        // battle screen is visible (play-test: a "waiting" save written at
        // battle end put the panel over the victory loot window).
        let screen_says_combat = self
            .screen
            .as_ref()
            .filter(|(_, at)| at.elapsed() < Duration::from_secs(2))
            .is_none_or(|(r, _)| r.context == screen::Context::Combat);
        // A popup on screen owns the overlay (its one badge, no panel): a
        // save arriving meanwhile still gets its advice record, but must
        // not hide the overlay or replace the popup model, and the
        // unchanged popup reading never re-asserts them (live run
        // 2026-12-13: badge never presented with the advisor started under
        // a popup).
        // The dungeon map (walk box) and the unrecognised-screen box own the
        // overlay the same way (live run 2026-12-15: every save written
        // while walking replaced the walk box with a hidden combat model, so
        // no box or badge was ever on screen on `dungeon_explore`).
        let screen_owns_overlay = screen.is_some_and(|r| {
            matches!(
                r.context,
                screen::Context::Popup | screen::Context::DungeonExplore
            ) || (r.context == screen::Context::Unknown && self.na_view)
        });
        if !screen_owns_overlay {
            self.visible = rec.status.shows_panel() && screen_says_combat;
            self.model = model;
            self.walk.view = false;
            // The decision the HUD now shows is the one on offer to the
            // Actuator (off: nothing happens).
            if self.act.is_some() {
                if screen_says_combat && matches!(rec.status, live::AdviceStatus::Advised) {
                    self.act_offer_combat(&rec, screen.as_ref());
                } else {
                    self.act_offer_none(None);
                }
            }
        }
        if self.defer_log {
            // A record that never got a frame is written, not replaced.
            if let Some((old, _)) = self.pending.take() {
                self.write(&old);
            }
            self.pending = Some((rec, started));
        } else {
            self.write(&rec);
        }
        true
    }

    /// `--screen-recog`: logs a change of the stable recognised screen (a
    /// `screen_recog` line); nothing else reads it yet.
    #[cfg_attr(not(any(windows, feature = "win32-typecheck")), allow(dead_code))]
    fn on_recognised(&mut self, r: Option<dd_app::screenrec::Reading>) {
        if r == self.recognised {
            return;
        }
        self.recognised = r;
        let line = dd_app::screenrec::log_line(unix_ms(), r.as_ref());
        if let Err(e) = writeln!(self.log, "{line}").and_then(|()| self.log.flush()) {
            eprintln!("warning: writing advice.jsonl failed: {e}");
        }
    }

    fn write(&mut self, rec: &AdviceRecord) {
        if let Err(e) = writeln!(self.log, "{}", rec.to_json()).and_then(|()| self.log.flush()) {
            eprintln!("warning: advice log: {e}");
        }
        let top = rec
            .ranked
            .first()
            .map(|a| a.short())
            .unwrap_or_else(|| "-".into());
        let win = rec
            .win_p
            .map(|p| format!("{:.0}%", p * 100.0))
            .unwrap_or_else(|| "n/a".into());
        let lag = rec
            .raid_mtime_ms
            .map(|m| format!("{} ms", rec.unix_ms.saturating_sub(m)))
            .unwrap_or_else(|| "n/a".into());
        println!(
            "#{} {} round {:?} turn {:?} actor {:?} top {top} win {win} (advise {:.0} ms, save->advice {lag})",
            rec.decision_id,
            rec.status.name(),
            rec.round,
            rec.current_turn,
            rec.actor.as_ref().map(|a| a.1.as_str()),
            rec.advise_ms
        );
        if self.png {
            let (w, h) = self.size;
            let path = self
                .out_dir
                .join("frames")
                .join(format!("decision-{:04}.png", rec.decision_id));
            // Highlights and badges come from the measured layout for this
            // client size (none unless 16:9).
            let anchors = AnchorSet::dd1_for_client(w, h);
            match render_hud(
                &mut self.renderer,
                &self.model,
                &self.cat,
                &anchors,
                w,
                h,
                &self.layout,
            ) {
                Some(pm) => {
                    if let Err(e) = pm.save_png(&path) {
                        eprintln!("warning: {}: {e}", path.display());
                    }
                }
                None => eprintln!("warning: empty frame"),
            }
        }
    }

    /// Writes a record still waiting for its frame after [`PENDING_MAX`]:
    /// while the overlay is hidden (game in the background with
    /// `--hide-in-background`, implied by `--capture-in-background`) no
    /// frame is rendered, and records were never written (live run
    /// 2026-12-13: 0 advice records in 5 minutes on the battle screen).
    /// Such records carry no `capture_to_frame` latency.
    #[cfg_attr(not(any(windows, feature = "win32-typecheck")), allow(dead_code))]
    fn flush_unrendered(&mut self) {
        if self
            .pending
            .as_ref()
            .is_some_and(|(_, started)| started.elapsed() >= PENDING_MAX)
            && let Some((rec, _)) = self.pending.take()
        {
            self.write(&rec);
        }
    }

    #[cfg_attr(not(any(windows, feature = "win32-typecheck")), allow(dead_code))]
    fn frame(&mut self, w: u32, h: u32, dpi: u32) -> Vec<u8> {
        let out = self.frame_inner(w, h, dpi);
        if let Some((mut rec, started)) = self.pending.take() {
            // From the start of the capture (or of the save read) to the
            // finished overlay frame; the present follows in the same poll.
            rec.latency
                .push(("capture_to_frame", started.elapsed().as_secs_f32() * 1000.0));
            self.write(&rec);
        }
        out
    }

    /// Which model the overlay shows now (one per recognised screen).
    fn current_view(&self) -> dd_app::hudbox::View {
        use dd_app::hudbox::View;
        if self.popup_view {
            View::Popup
        } else if self.na_view {
            View::NotRecognised
        } else if self.walk.view {
            View::Walk
        } else {
            View::Combat
        }
    }

    /// Whether a screen-area copy (which contains our overlay) may be read:
    /// not while the overlay shows the popup or the not-recognised box.
    #[cfg_attr(not(any(windows, feature = "win32-typecheck")), allow(dead_code))]
    fn screen_copy_allowed(&self) -> bool {
        !(self.visible
            && matches!(
                self.current_view(),
                dd_app::hudbox::View::Popup | dd_app::hudbox::View::NotRecognised
            ))
    }

    fn frame_inner(&mut self, w: u32, h: u32, dpi: u32) -> Vec<u8> {
        if !self.visible {
            // An empty frame hides the overlay (run_until).
            self.note_overlay_hidden();
            return Vec::new();
        }
        let view = self.current_view();
        let layout = dd_app::hudbox::layout_for(view, &self.layout, dpi);
        let anchors = AnchorSet::dd1_for_client(w, h);
        // M3: what the frame handed to the overlay really shows decides the
        // badge clocks and the heartbeat's badge numbers, not what the
        // model asked for.
        match dd_ui::render_hud_frame(
            &mut self.renderer,
            &self.model,
            &self.cat,
            &anchors,
            w,
            h,
            &layout,
        ) {
            Some((pm, presented)) => {
                self.presented_badges = presented.badge_anchors.clone();
                // Review A3 of PR #86: the confirm text counts as shown only
                // if the renderer really drew it in this frame (a note the
                // layout dropped is not shown). Taken from what the frame
                // presented, never from the model's notes.
                let confirm_visible = presented_confirm_text(&presented.note_keys);
                let drawn = self.presented_badges.clone();
                if let Some(act) = self.act.as_mut() {
                    act.on_frame(&self.model, &drawn, confirm_visible);
                }
                if view == dd_app::hudbox::View::Combat && !self.presented_badges.is_empty() {
                    self.combat_badge_since.get_or_insert_with(Instant::now);
                } else {
                    self.combat_badge_since = None;
                }
                if view == dd_app::hudbox::View::Popup {
                    self.popup_display.on_presented(&self.presented_badges);
                } else {
                    self.popup_display.on_hidden();
                }
                self.walk
                    .note_presented((view == dd_app::hudbox::View::Walk).then_some(&presented));
                self.box_view = Some(view);
                self.box_clock.on_presented(&presented);
                self.box_drawn = Some(presented);
                dd_ui::to_bgra_premultiplied(&pm)
            }
            None => {
                // Render failure: nothing was presented.
                self.note_overlay_hidden();
                Vec::new()
            }
        }
    }

    /// The overlay shows nothing (hidden, game minimized, render failure):
    /// no badge is presented any more (M3).
    #[cfg_attr(not(any(windows, feature = "win32-typecheck")), allow(dead_code))]
    fn note_overlay_hidden(&mut self) {
        if let Some(act) = self.act.as_mut() {
            act.on_hidden();
        }
        self.presented_badges.clear();
        self.combat_badge_since = None;
        self.popup_display.on_hidden();
        self.walk.note_presented(None);
        self.box_view = None;
        self.box_clock.on_hidden();
        self.box_drawn = None;
    }

    /// D-081: a hardware F10 press (OS event time `at`) reached the overlay
    /// loop. It waits for the next heartbeat, which decides whether it mints
    /// a grant (`dd_app::start`); the first one pending is kept.
    #[cfg_attr(not(any(windows, feature = "win32-typecheck")), allow(dead_code))]
    fn f10_press(&mut self, press: &dd_ui::control::StartPress) {
        let ms = unix_ms().saturating_sub(press.at().elapsed().as_millis());
        self.start.note_key(ms);
        self.f10_press_pending.get_or_insert(ms);
        if let Some(act) = self.act.as_ref() {
            // a hardware key of the user's own: covers at most one click
            act.note_start_press(press.at());
        }
    }

    /// D-081: any other hardware F10 event (release, repeat, refused press).
    #[cfg_attr(not(any(windows, feature = "win32-typecheck")), allow(dead_code))]
    fn f10_key(&mut self, at: Instant) {
        self.start
            .note_key(unix_ms().saturating_sub(at.elapsed().as_millis()));
    }

    /// D-081: an emergency-stop chord was seen: F10 is off for this run.
    #[cfg_attr(not(any(windows, feature = "win32-typecheck")), allow(dead_code))]
    fn f10_cancel(&mut self) {
        self.f10_cancel_pending = true;
    }

    #[cfg_attr(not(any(windows, feature = "win32-typecheck")), allow(dead_code))]
    fn set_f10_listening(&mut self, on: bool) {
        self.f10_listening = on;
    }

    /// Whether the game window was in front at the last poll.
    #[cfg_attr(not(any(windows, feature = "win32-typecheck")), allow(dead_code))]
    fn note_foreground(&mut self, in_front: bool) {
        self.foreground = Some((in_front, Instant::now()));
    }

    /// D-081: feeds this heartbeat's facts to the F10 consent tracker.
    #[allow(clippy::too_many_arguments)]
    fn update_f10(
        &mut self,
        now: u128,
        screen: &str,
        identity: Option<dd_app::popup::GameIdentity>,
        button: Option<screen::PopupButton>,
        button_verified: bool,
        popup_badge_ms: Option<u128>,
        d064_gates_open: bool,
    ) {
        let press = self.f10_press_pending.take();
        let cancel = std::mem::take(&mut self.f10_cancel_pending);
        let on_start_screen = matches!(screen, "popup" | "combat");
        // The extra other-slot listing (names and times only, the D-064
        // module, same arguments as D-076) runs only while a popup or combat
        // screen is shown and before expiry, so "ready" is accurate.
        let need_quiet = on_start_screen && now < dd_app::start::F10_EXPIRES_MS;
        let quiet = if need_quiet {
            identity.and_then(|(_, created)| {
                self.slot_root.as_deref().map(|root| {
                    dd_app::slot_quiet::other_slots_quiet(root, "profile_1", u128::from(created))
                })
            })
        } else {
            None
        };
        let in_combat_view = self.visible && !self.popup_view && screen == "combat";
        let input = dd_app::start::StartInput {
            now_ms: now,
            uptime_ms: self.started_at.elapsed().as_millis(),
            press_ms: press,
            cancel,
            stop_file_present: dd_app::start::stop_file_present(self.stop_path.as_deref()),
            game_foreground: self
                .foreground
                .is_some_and(|(f, at)| f && at.elapsed() < Duration::from_secs(2)),
            screen,
            sig: self.state_sig.map(|(s, _)| s),
            button,
            button_verified,
            identity,
            profile: self.profile,
            slot_root_detected: self.slot_root.is_some(),
            others_quiet_since_game_start: quiet,
            raid_mtime_ms: self.save.as_ref().and_then(|w| w.raid_mtime_ms),
            battle_anchor: self.popup_chain.anchor_ms().is_some(),
            popup_badge_ms,
            ranked_action: in_combat_view && !self.model.actions.is_empty(),
            combat_badge_ms: self
                .combat_badge_since
                .filter(|_| in_combat_view)
                .map(|t| t.elapsed().as_millis()),
            d064_gates_open,
            popup_latch_open: self.f10_popup_latch,
        };
        self.start.update(&input);
    }

    /// The `box_*` heartbeat fields: what the last presented frame really
    /// showed of the ranked-action box (the view, how long its top number has
    /// been up, that number, the sum of every number drawn, the row count,
    /// and the named n/a reason when nothing is ranked). All null while no
    /// frame is presented.
    fn box_fields(&self, act_live: bool) -> String {
        // Closed (all null) while the advisor's own Actuator is live: no
        // helper may read a drawn number then (review A-a of PR #86).
        let shown = self.visible && self.box_drawn.is_some() && !act_live;
        let view = self
            .box_view
            .filter(|_| shown)
            .map_or("null".to_string(), |v| format!("\"{}\"", v.name()));
        let num = |v: Option<u128>| v.map_or("null".to_string(), |v| v.to_string());
        let (ms, pct, sum) = if shown {
            (
                self.box_clock.ms(),
                self.box_clock.pct().map(u128::from),
                self.box_clock.sum().map(u128::from),
            )
        } else {
            (None, None, None)
        };
        let rows = self
            .box_drawn
            .as_ref()
            .filter(|_| shown)
            .map_or("null".to_string(), |p| p.rows.len().to_string());
        let na = self
            .box_drawn
            .as_ref()
            .filter(|_| shown)
            .and_then(|p| p.na_reason.as_ref())
            .map_or("null".to_string(), |t| dd_app::hudbox::json_string(t));
        format!(
            ",\"box_view\":{view},\"box_ms\":{},\"box_pct\":{},\"box_sum\":{},\"box_rows\":{rows},\"box_na\":{na}",
            num(ms),
            num(pct),
            num(sum)
        )
    }

    /// The `f10_*` heartbeat fields (D-081), as `,"key":value` pairs.
    fn f10_fields(&self) -> String {
        let list = |l: &[&str]| {
            l.iter()
                .map(|b| format!("\"{b}\""))
                .collect::<Vec<_>>()
                .join(",")
        };
        // Under --act (re-review A6 of PR #86) the helpers stand down, and the
        // published F10 grant, key and press times are null and the listener
        // reads as off: nothing a helper could mistake for a usable grant.
        // The advisor's own state (and the Actuator's run gate) is unchanged.
        let act_live = self.act_live();
        let g = self.start.grant().filter(|_| !act_live);
        let num = |v: Option<u128>| v.map_or("null".to_string(), |v| v.to_string());
        format!(
            ",\"f10_enabled\":{},\"f10_grant_kind\":{},\"f10_press_ms\":{},\"f10_grant_expires_ms\":{},\"f10_quiet_since_ms\":{},\"f10_last_key_ms\":{},\"f10_last_press_ms\":{},\"f10_stable\":{},\"f10_blockers\":[{}],\"f10_last_refusal\":[{}],\"first_click_needs_f10\":{},\"f10_popup_latched\":{}",
            self.f10_listening && !act_live,
            g.map_or("null".into(), |g| format!("\"{}\"", g.kind.name())),
            num(g.map(|g| g.press_ms)),
            num(g.map(dd_app::start::Grant::expires_ms)),
            // A live grant means every other slot was verified quiet since
            // the game process start at this heartbeat (names and times).
            num(g.and_then(|g| g.identity()).map(|(_, c)| u128::from(c))),
            num(self.start.last_key_ms().filter(|_| !act_live)),
            num(self.start.last_press_ms().filter(|_| !act_live)),
            self.start.stable(),
            list(self.start.blockers()),
            list(self.start.last_refusal()),
            !self.auto_first_click,
            !self.f10_popup_latch,
        )
    }

    /// The followed Darkest process, read every 2 s by the overlay loop.
    #[cfg_attr(not(any(windows, feature = "win32-typecheck")), allow(dead_code))]
    fn set_game_identity(&mut self, id: Option<(u32, u64)>) {
        self.game_identity = id.map(|i| (i, Instant::now()));
    }
}

fn run_once(args: &Args, dir: &Path) -> ExitCode {
    let mut s = match Session::new(args) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
    };
    match live::read_snapshot(dir) {
        Ok(snapshot) => {
            s.on_snapshot(live::WatchedSnapshot {
                snapshot,
                raid_mtime_ms: None,
            });
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run_watch(args: &Args, dir: &Path) -> ExitCode {
    let mut watch = match SaveWatch::new(dir, Duration::from_millis(args.settle_ms)) {
        Ok(w) => w,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
    };
    let session = match Session::new(args) {
        Ok(s) => Rc::new(RefCell::new(s)),
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
    };
    let deadline = Instant::now() + Duration::from_secs(args.seconds);
    let mut last_err: Option<String> = None;
    let tick = {
        let session = Rc::clone(&session);
        move || -> Option<bool> {
            if Instant::now() >= deadline {
                return None;
            }
            let hud = session.borrow_mut().heartbeat();
            match watch.poll() {
                Some(Ok(w)) => {
                    last_err = None;
                    Some(session.borrow_mut().on_snapshot(w) || hud)
                }
                Some(Err(e)) => {
                    if last_err.as_deref() != Some(e.as_str()) {
                        eprintln!("save read (will retry): {e}");
                        last_err = Some(e);
                    }
                    Some(hud)
                }
                None => Some(hud),
            }
        }
    };
    println!(
        "watching {} for {} s (read-only); log {}",
        dir.display(),
        args.seconds,
        args.out_dir.join("advice.jsonl").display()
    );
    if args.overlay {
        return overlay(args, session, tick);
    }
    let mut tick = tick;
    while tick().is_some() {
        std::thread::sleep(Duration::from_millis(100));
    }
    ExitCode::SUCCESS
}

/// `PrintWindow` makes the game's window draw itself into our bitmap, so a
/// hung game window would block the caller. It runs on a worker thread; a
/// capture that does not finish within [`CAPTURE_TIMEOUT`] is abandoned for
/// that poll, and no new request is sent until the old one returns.
#[cfg(any(windows, feature = "win32-typecheck"))]
struct CaptureWorker {
    tx: std::sync::mpsc::Sender<(dd_ui::win32::GameWindow, i32, i32)>,
    rx: std::sync::mpsc::Receiver<Result<Vec<u8>, dd_ui::win32::Win32Error>>,
    pending: bool,
}

#[cfg(any(windows, feature = "win32-typecheck"))]
const CAPTURE_TIMEOUT: Duration = Duration::from_millis(250);

#[cfg(any(windows, feature = "win32-typecheck"))]
impl CaptureWorker {
    fn new() -> Self {
        let (tx, req_rx) = std::sync::mpsc::channel::<(dd_ui::win32::GameWindow, i32, i32)>();
        let (res_tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            while let Ok((gw, w, h)) = req_rx.recv() {
                let r = dd_ui::win32::capture_window_client(gw, w, h);
                if res_tx.send(r).is_err() {
                    break;
                }
            }
        });
        CaptureWorker {
            tx,
            rx,
            pending: false,
        }
    }

    /// `None`: busy or timed out (skip this poll).
    fn capture(
        &mut self,
        gw: dd_ui::win32::GameWindow,
        w: i32,
        h: i32,
    ) -> Option<Result<Vec<u8>, dd_ui::win32::Win32Error>> {
        if self.pending {
            // An abandoned capture finished meanwhile: drop its stale frame.
            match self.rx.try_recv() {
                Ok(_) => self.pending = false,
                Err(_) => return None,
            }
        }
        self.tx.send((gw, w, h)).ok()?;
        match self.rx.recv_timeout(CAPTURE_TIMEOUT) {
            Ok(r) => Some(r),
            Err(_) => {
                self.pending = true;
                None
            }
        }
    }
}

/// Sets up the Actuator wiring for `--act` / `--act-dry-run`: the safety
/// root (with the sealed mouse-input backend only when live; dry-run keeps the
/// backend that refuses every event), the spare-slot designation (live), the
/// hook thread (stop hotkeys, hardware confirm key, mouse hook, heartbeat) and
/// the controller. Any failure is fatal: the user asked for the Actuator, so
/// the advisor does not silently run without its gates.
#[cfg(any(windows, feature = "win32-typecheck"))]
fn build_act(
    args: &Args,
    session: &Rc<RefCell<Session>>,
) -> Result<Option<dd_ui::win32::safety::SafetyService>, String> {
    let flags = args.act;
    if flags.mode == ActMode::Off {
        return Ok(None);
    }
    let (profile, remote, out_dir) = {
        let s = session.borrow();
        (s.profile, s.slot_root.clone(), s.out_dir.clone())
    };
    let profile = profile.filter(|p| *p != 0).ok_or(
        "--act needs --save-dir of a spare slot (profile_1 or higher); profile_0 is never played",
    )?;
    let root = if flags.mode == ActMode::Live {
        // The one place the sealed input backend is installed.
        dd_act::win::install(actwire::gate_config())
    } else {
        dd_ui::control::SafetyRoot::install(actwire::gate_config())
    }
    .map_err(|_| "the safety root was already installed in this process")?;
    if flags.mode == ActMode::Live {
        let remote = remote.ok_or(
            "--act needs the Steam save folder of the watched slot (Steam detection did not report it)",
        )?;
        actwire::arm_spare_slot(&root.slot, &remote, profile)?;
    }
    if flags.mode == ActMode::Live {
        // Review F1 of PR #86: the helpers trust one advisor's heartbeat, so
        // a live Actuator run starts only when it is the only dd-advisor.
        let ids = dd_ui::win32::safety::process_ids_named("dd-advisor.exe")
            .map_err(|e| format!("cannot list the running processes: {e}"))?;
        let others = other_advisor_pids(&ids, std::process::id());
        if !others.is_empty() {
            return Err(format!(
                "--act needs to be the only dd-advisor process; another one is running (pid {})",
                others
                    .iter()
                    .map(u32::to_string)
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
    }
    let (parts, hooks) = actwire::split_root(root);
    if flags.mode == ActMode::Live {
        // Ctrl+C / console close / logoff / shutdown latch the stop and
        // release a held button or an in-flight click before the process
        // ends (review A4 of PR #86). Fatal if it cannot be installed.
        dd_ui::win32::safety::install_console_stop(parts.gate.clone())
            .map_err(|e| format!("the console-close stop could not be installed: {e}"))?;
    }
    let service =
        dd_ui::win32::safety::SafetyService::start(hooks.stop, hooks.hotkeys, hooks.gestures)
            .map_err(|e| format!("the safety hooks could not start: {e}"))?;
    let stop_file = dd_act::StopFile::default_path()
        .ok_or("no user profile folder: the STOP file location is unknown")?;
    let ctl = ActController::new(
        flags,
        actwire::ActEnv {
            host: std::sync::Arc::new(dd_act::win::WinHost),
            mouse: service.mouse(),
            stop_file,
            log_dir: out_dir,
            profile,
        },
        parts,
    )?;
    println!(
        "act: {} (spare slot profile_{profile}; input log {}); emergency stop and STOP file armed",
        if flags.mode == ActMode::Live {
            "LIVE, single-step, F9 confirms each click"
        } else {
            "dry-run, no input"
        },
        ctl.log_path()
            .map_or_else(String::new, |p| p.display().to_string()),
    );
    session.borrow_mut().set_act(ctl);
    Ok(Some(service))
}

#[cfg(any(windows, feature = "win32-typecheck"))]
fn overlay(
    args: &Args,
    session: Rc<RefCell<Session>>,
    mut save_tick: impl FnMut() -> Option<bool>,
) -> ExitCode {
    use dd_ui::win32::{self, GameWindow, OverlayOptions, Target};
    let dpi_set = win32::enable_per_monitor_dpi_awareness();
    // The game window is found through the verified DD1 process (image
    // path inside the install found by Steam detection, never the
    // user-supplied --game-dir or the title; review M-2 follow-up).
    let Some(ident_dir) = detection().game_dir else {
        eprintln!("error: Steam detection did not find Darkest Dungeon; the overlay needs it");
        return ExitCode::FAILURE;
    };
    let game_dir = ident_dir.to_string_lossy().into_owned();
    let Some(gw) = GameWindow::find_dd1(&game_dir) else {
        eprintln!(
            "error: no single running Darkest Dungeon process with a window under {game_dir}"
        );
        return ExitCode::FAILURE;
    };
    let act_service = match build_act(args, &session) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
    };
    let mut capture = CaptureWorker::new();
    let mut last_identity_check = Instant::now();
    session.borrow_mut().defer_log = true;
    let use_screen = args.screen;
    let in_background = args.capture_in_background;
    // Background frames must be fresh: a frame identical to the previous
    // one (PrintWindow of an occluded window can return a stale image) is
    // not read, so a stale battle frame never keeps the heartbeat on
    // "combat" (it falls back to "none" after 2 s).
    let mut last_frame_hash: Option<u64> = None;
    let tick_session = Rc::clone(&session);
    // `--screen-recog` (default off): calibrated probes for the screens the
    // HP-bar reader cannot see. Without the flag nothing is loaded or read.
    let mut recog = match args
        .screen_recog
        .as_deref()
        .map(dd_app::screenrec::calib::load_table)
    {
        None => None,
        Some(Ok(t)) => {
            eprintln!(
                "screen recogniser on; calibrated screens: {:?}",
                t.recognisable()
                    .iter()
                    .map(|l| l.name())
                    .collect::<Vec<_>>()
            );
            Some(dd_app::screenrec::ScreenRecogniser::new(t))
        }
        Some(Err(e)) => {
            eprintln!("error: --screen-recog: {e}");
            return ExitCode::FAILURE;
        }
    };
    // D-081: the user's F10 (and any stop chord) through a listen-only
    // low-level hook on this thread, which the overlay loop pumps. Without
    // it no first click of a run can start (fail closed).
    let mut f10_hook = if args.no_f10 {
        None
    } else {
        match win32::safety::StartKeyHook::install() {
            Ok(h) => Some(h),
            Err(e) => {
                eprintln!(
                    "warning: the F10 listener could not be installed ({e}); the first click of a run cannot start"
                );
                None
            }
        }
    };
    session
        .borrow_mut()
        .set_f10_listening(f10_hook.as_ref().is_some_and(|h| h.is_alive()));
    // Each poll: the save watcher, then (game in front only) one read-only
    // capture of the client area through the screen reader.
    let tick = move || -> Option<bool> {
        tick_session.borrow_mut().flush_unrendered();
        if let Some(h) = f10_hook.as_mut() {
            // A hook thread that died or stopped answering turns F10 off.
            tick_session.borrow_mut().set_f10_listening(h.is_alive());
            for ev in h.poll() {
                let mut s = tick_session.borrow_mut();
                match ev {
                    dd_ui::control::StartKeyEvent::Press(p) => s.f10_press(&p),
                    dd_ui::control::StartKeyEvent::F10Other { at } => s.f10_key(at),
                    dd_ui::control::StartKeyEvent::Cancel { .. } => s.f10_cancel(),
                }
            }
        }
        let geom = gw.geometry();
        tick_session.borrow_mut().note_foreground(
            geom.is_some_and(|g| g.state.foreground_is_game && !g.minimized && g.state.visible),
        );
        // The Actuator wiring: hardware confirm presses first, then one poll.
        let act_dirty = match act_service.as_ref() {
            Some(svc) => {
                let gestures = svc.poll();
                let alive = svc.is_alive();
                let mut s = tick_session.borrow_mut();
                for g in gestures {
                    s.act_gesture(g);
                }
                s.act_tick(alive)
            }
            None => false,
        };
        let mut dirty = save_tick()? | act_dirty;
        // The followed window must still belong to DD1 (a closed game's
        // window handle can be reused by another program).
        if last_identity_check.elapsed() >= Duration::from_secs(2) {
            last_identity_check = Instant::now();
            tick_session
                .borrow_mut()
                .set_game_identity(gw.process_identity());
            if !gw
                .process_image()
                .is_some_and(|img| dd_save::steam::is_dd1_image(&img, &game_dir))
            {
                eprintln!("the followed window no longer belongs to Darkest Dungeon; stopping");
                return None;
            }
        }
        if !use_screen {
            return Some(dirty);
        }
        let Some(g) = geom else {
            return Some(dirty);
        };
        // Normally only while the game is in front. With
        // --capture-in-background (D-063 experiment) also behind other
        // windows, from the game window's own content only.
        let in_front = g.state.foreground_is_game;
        if g.minimized || !g.state.visible || (!in_front && !in_background) {
            tick_session.borrow_mut().note_overlay_hidden();
            return Some(dirty);
        }
        let t0 = Instant::now();
        // The game window's own content; the screen area only when nothing
        // else covers it (review M-2).
        // Frame dumps only from the game window's own content (never the
        // screen-area fallback, which may contain other windows).
        let mut own_window = true;
        let px = match capture.capture(gw, g.client.width(), g.client.height()) {
            Some(Ok(px)) => px,
            // Still busy with an earlier frame (the game's window did not
            // answer in time): skip this poll, never block the HUD.
            None => return Some(dirty),
            // A screen-area copy contains our own overlay, so while the popup
            // or the not-recognised box is up it is not read (the popup
            // probes would see the box; `dd-hud.md` 5.3). The box also sits
            // in the one corner the probes do not use.
            Some(Err(_))
                if in_front
                    && tick_session.borrow().screen_copy_allowed()
                    && win32::window_is_unobstructed(gw, g.client) =>
            {
                own_window = false;
                match win32::capture_screen_rect(g.client) {
                    Ok(px) => px,
                    Err(_) => return Some(dirty),
                }
            }
            Some(Err(_)) => return Some(dirty),
        };
        if !in_front {
            let h = frame_hash(&px);
            if last_frame_hash == Some(h) {
                return Some(dirty);
            }
            last_frame_hash = Some(h);
        } else {
            last_frame_hash = None;
        }
        let capture_ms = t0.elapsed().as_secs_f32() * 1000.0;
        let t1 = Instant::now();
        let frame = screen::Frame {
            width: g.client.width() as u32,
            height: g.client.height() as u32,
            order: screen::PixelOrder::Bgra,
            pixels: &px,
        };
        let read = screen::read(&frame);
        let read_ms = t1.elapsed().as_secs_f32() * 1000.0;
        if let Some(rec) = recog.as_mut() {
            let stable = rec.push(&frame, read.context);
            tick_session.borrow_mut().on_recognised(stable);
        }
        // Dumps: own-window frames of the battle screen only, re-checking
        // that the window still exists and belongs to DD1.
        if own_window
            && read.context == screen::Context::Combat
            && gw.geometry().is_some()
            && gw
                .process_image()
                .is_some_and(|img| dd_save::steam::is_dd1_image(&img, &game_dir))
        {
            tick_session.borrow_mut().maybe_dump(
                &px,
                g.client.width() as u32,
                g.client.height() as u32,
                &read,
            );
        }
        dirty |= tick_session.borrow_mut().on_screen(
            read,
            t0,
            vec![("capture", capture_ms), ("read", read_ms)],
        );
        Some(dirty)
    };
    let opts = OverlayOptions {
        exclude_from_capture: false,
        // Stays over the game while another window has focus; hidden only
        // when the game is minimized, invisible or closed (user feedback).
        hide_when_game_not_foreground: args.hide_in_background,
    };
    let render = |w: u32, h: u32, dpi: u32| session.borrow_mut().frame(w, h, dpi);
    match win32::run_until(Target::Window(gw), &opts, tick, render) {
        Ok(report) => {
            println!("--- OVERLAY SUMMARY ---");
            println!("dpi_awareness_set: {dpi_set}");
            println!("per_monitor_dpi_aware: {}", report.per_monitor_dpi_aware);
            match report.last_geom {
                Some(g) => println!(
                    "followed_window: client {}x{} mode {:?} dpi {} foreground {}",
                    g.client.width(),
                    g.client.height(),
                    g.mode,
                    g.dpi,
                    g.state.foreground_is_game
                ),
                None => println!("followed_window: none"),
            }
            println!(
                "hidden_in_background_polls: {} last_hide: {:?} present_errors: {}",
                report.background_polls, report.last_hide, report.present_errors
            );
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("overlay error: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(not(any(windows, feature = "win32-typecheck")))]
fn overlay(
    args: &Args,
    _session: Rc<RefCell<Session>>,
    mut tick: impl FnMut() -> Option<bool>,
) -> ExitCode {
    if args.act.mode != ActMode::Off {
        eprintln!("error: --act and --act-dry-run are Windows-only");
        return ExitCode::FAILURE;
    }
    let _ = screen::read; // the screen reader needs the Windows capture
    eprintln!("(the overlay is Windows-only; writing PNG frames and the log instead)");
    while tick().is_some() {
        std::thread::sleep(Duration::from_millis(100));
    }
    ExitCode::SUCCESS
}

/// `dd-advisor read-png FILE...`: runs the screen reader on screenshots of
/// the game's client area (calibration and regression evidence; reads only
/// the given PNG files).
fn read_png(files: impl Iterator<Item = String>) -> ExitCode {
    let mut code = ExitCode::SUCCESS;
    for f in files {
        match std::fs::read(&f)
            .ok()
            .and_then(|b| dd_ui::Pixmap::decode_png(&b).ok())
        {
            Some(pm) => {
                let frame = screen::Frame {
                    width: pm.width(),
                    height: pm.height(),
                    order: screen::PixelOrder::Rgba,
                    pixels: pm.data(),
                };
                let t = Instant::now();
                let r = screen::read(&frame);
                if let Some(m) = screen::popup_measures(&frame) {
                    println!("{f}: popup probes {m:?} -> popup {}", m.is_popup());
                }
                println!(
                    "{f}: {} actor {:?} selected {:?}{} heroes {:?} enemies {:?} ({:.2} ms)",
                    r.context.name(),
                    r.acting_hero_rank,
                    r.selected_slot,
                    if r.selection_unknown {
                        " (unknown)"
                    } else {
                        ""
                    },
                    r.hero_hp.map(|v| v.map(|x| (x * 100.0).round() as u8)),
                    r.enemy_hp.map(|v| v.map(|x| (x * 100.0).round() as u8)),
                    t.elapsed().as_secs_f32() * 1000.0
                );
            }
            None => {
                eprintln!("{f}: not a readable PNG");
                code = ExitCode::FAILURE;
            }
        }
    }
    code
}

fn main() -> ExitCode {
    let mut argv = std::env::args().skip(1);
    match argv.next().as_deref() {
        Some("advise") => {}
        Some("read-png") => return read_png(argv),
        Some("screen-calib") => return dd_app::screenrec::calib::run(argv),
        Some("--version") => {
            println!("dd-advisor {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    }
    let args = match parse(argv) {
        Ok(a) => a,
        Err(e) => {
            if !e.is_empty() {
                eprintln!("error: {e}");
            }
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    if args.game_dir.as_os_str().is_empty() {
        eprintln!("error: Darkest Dungeon was not found; pass --game-dir or set DD_GAME_DIR");
        return ExitCode::FAILURE;
    }
    let watched_dir = args.once.clone().or_else(|| args.save_dir.clone());
    if let Err(e) = check_out_dir(&args.out_dir, watched_dir.as_deref(), &args.game_dir) {
        eprintln!("error: {e}");
        return ExitCode::from(2);
    }
    if let Some(dir) = args.once.clone() {
        return run_once(&args, &dir);
    }
    let dir = args.save_dir.clone().unwrap_or_default();
    run_watch(&args, &dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identical_frames_hash_alike_and_changed_frames_differ() {
        let a = vec![7u8; 4096];
        let mut b = a.clone();
        assert_eq!(frame_hash(&a), frame_hash(&b));
        b[700] = 8; // a sampled byte (multiple of 7)
        assert_ne!(frame_hash(&a), frame_hash(&b));
    }

    #[test]
    fn capture_in_background_hides_the_panel_in_background_unless_shown() {
        let base = ["--save-dir", "X:/s/profile_1"];
        let args = |extra: &[&str]| {
            let v: Vec<String> = base.iter().chain(extra).map(|s| s.to_string()).collect();
            parse(v.into_iter()).unwrap()
        };
        assert!(!args(&[]).hide_in_background);
        assert!(args(&["--capture-in-background"]).hide_in_background);
        assert!(!args(&["--capture-in-background", "--show-in-background"]).hide_in_background);
    }

    fn first_click_base() -> FirstClick {
        let now = 1_797_088_000_000u128;
        FirstClick {
            now_ms: now,
            uptime_ms: 31_000,
            profile: Some(1),
            combat_streak: 5,
            party_matches: true,
            party_stable_streak: 5,
            watched_slot_idle: true,
            save_in_battle: true,
            raid_mtime_ms: Some(now - 60_000),
            slot_root_detected: true,
            other_slots_quiet: true,
            battle_seen_ms: Some(now - 40_000),
            first_battle_ms: Some(now - 40_000),
        }
    }

    /// D-064: every condition holds, then each one alone failing refuses.
    #[test]
    fn first_click_gate_needs_every_condition() {
        assert!(first_click_allowed(&first_click_base()));
        assert!(first_click_blockers(&first_click_base()).is_empty());
        type Change = Box<dyn Fn(&mut FirstClick)>;
        let cases: Vec<(&str, Change)> = vec![
            (
                "expired",
                Box::new(|f| {
                    let shift = FIRST_CLICK_EXPIRES_MS - f.now_ms;
                    f.now_ms += shift;
                    f.raid_mtime_ms = f.raid_mtime_ms.map(|m| m + shift);
                    f.battle_seen_ms = f.battle_seen_ms.map(|m| m + shift);
                    f.first_battle_ms = f.first_battle_ms.map(|m| m + shift);
                }),
            ),
            ("not_profile_1", Box::new(|f| f.profile = Some(0))),
            ("not_profile_1", Box::new(|f| f.profile = Some(2))),
            ("not_profile_1", Box::new(|f| f.profile = None)),
            ("uptime", Box::new(|f| f.uptime_ms = 29_999)),
            ("screen_streak", Box::new(|f| f.combat_streak = 4)),
            ("party_mismatch", Box::new(|f| f.party_matches = false)),
            ("party_not_stable", Box::new(|f| f.party_stable_streak = 4)),
            (
                "watched_slot_changed",
                Box::new(|f| f.watched_slot_idle = false),
            ),
            ("save_not_in_battle", Box::new(|f| f.save_in_battle = false)),
            (
                "raid_age",
                Box::new(|f| f.raid_mtime_ms = Some(f.now_ms - FIRST_CLICK_MAX_RAID_AGE_MS - 1)),
            ),
            (
                "save_folder_not_detected",
                Box::new(|f| f.slot_root_detected = false),
            ),
            (
                "other_slots_not_quiet",
                Box::new(|f| f.other_slots_quiet = false),
            ),
            (
                "not_first_battle",
                Box::new(|f| f.battle_seen_ms = Some(f.now_ms - 5_000)),
            ),
            (
                "save_written_in_battle",
                Box::new(|f| f.raid_mtime_ms = Some(f.now_ms - 30_000)),
            ),
        ];
        for (name, change) in cases {
            let mut f = first_click_base();
            change(&mut f);
            assert!(!first_click_allowed(&f), "{name}");
            assert_eq!(first_click_blockers(&f), vec![name], "{name}");
        }
        // A raid time in the future is too new and after the battle start.
        let mut f = first_click_base();
        f.raid_mtime_ms = Some(f.now_ms + 1);
        assert_eq!(
            first_click_blockers(&f),
            vec!["raid_age", "save_written_in_battle"]
        );
        // Missing values close the gate and are named.
        let mut f = first_click_base();
        f.raid_mtime_ms = None;
        assert_eq!(first_click_blockers(&f), vec!["raid_age"]);
        let mut f = first_click_base();
        f.battle_seen_ms = None;
        assert_eq!(first_click_blockers(&f), vec!["battle_start_unknown"]);
        // D-065: the limit is 6 h. Live run 2026-12-13 (a 51-minute-old
        // save) passes the age now; exactly 6 h passes, 6 h + 1 ms not.
        assert_eq!(FIRST_CLICK_MAX_RAID_AGE_MS, 6 * 60 * 60 * 1000);
        let mut f = first_click_base();
        f.raid_mtime_ms = Some(f.now_ms - 51 * 60_000);
        assert!(first_click_blockers(&f).is_empty());
        f.raid_mtime_ms = Some(f.now_ms - FIRST_CLICK_MAX_RAID_AGE_MS);
        assert!(first_click_blockers(&f).is_empty());
        f.raid_mtime_ms = Some(f.now_ms - FIRST_CLICK_MAX_RAID_AGE_MS - 1);
        assert_eq!(first_click_blockers(&f), vec!["raid_age"]);
    }

    #[test]
    fn party_streak_counts_only_passing_checks_on_an_unchanged_state() {
        let a = [62, 39, 29, 53, 1];
        let b = [62, 39, 29, 50, 1];
        let mut n = 0;
        let mut last: Option<&[i32]> = None;
        for _ in 0..5 {
            n = next_party_streak(n, true, true, Some(&a), last);
            last = Some(&a);
        }
        assert_eq!(n, 5);
        // HP moved: start again.
        assert_eq!(next_party_streak(n, true, true, Some(&b), Some(&a)), 1);
        // A failed check or no state: 0.
        assert_eq!(next_party_streak(n, false, true, Some(&a), Some(&a)), 0);
        assert_eq!(next_party_streak(n, true, true, None, Some(&a)), 0);
    }

    /// Review of #29: five heartbeats on one single screen reading are not
    /// a stable streak (only new readings count).
    #[test]
    fn five_heartbeats_on_a_single_reading_do_not_make_a_streak() {
        let a = [62, 39, 29, 53, 1];
        let mut n = next_party_streak(0, true, true, Some(&a), None);
        for _ in 0..4 {
            n = next_party_streak(n, true, false, Some(&a), Some(&a));
        }
        assert_eq!(n, 1);
        assert!(n < FIRST_CLICK_PARTY_STREAK);
    }

    #[test]
    fn first_click_party_check_needs_count_hp_and_the_save_actor() {
        let hp = [(0.62, 0.66), (0.39, 0.36), (0.29, 0.29), (0.53, 0.49)];
        assert!(first_party_matches(4, 4, &hp, Some(1), Some(1)));
        // D-065: 0.05 tolerance: exactly 0.05 (exactly representable
        // values) passes, just above fails; 0.06 off fails.
        assert!(first_party_matches(1, 1, &[(0.0, 0.05)], Some(1), Some(1)));
        assert!(!first_party_matches(
            1,
            1,
            &[(0.0, 0.0501)],
            Some(1),
            Some(1)
        ));
        let off6 = [(0.62, 0.68), (0.39, 0.36), (0.29, 0.29), (0.53, 0.49)];
        assert!(!first_party_matches(4, 4, &off6, Some(1), Some(1)));
        assert!(!first_party_matches(3, 4, &hp[..3], Some(1), Some(1)));
        assert!(!first_party_matches(4, 4, &hp, Some(2), Some(1)));
        assert!(!first_party_matches(4, 4, &hp, None, Some(1)));
        assert!(!first_party_matches(4, 4, &hp, Some(1), None));
        let off = [(0.62, 0.75), (0.39, 0.36), (0.29, 0.29), (0.53, 0.48)];
        assert!(!first_party_matches(4, 4, &off, Some(1), Some(1)));
        assert!(!first_party_matches(0, 0, &[], Some(1), Some(1)));
    }

    #[test]
    fn state_sig_since_resets_on_change_and_stays_when_unchanged() {
        let a = next_state_sig(None, 1, 100);
        assert_eq!(a, (1, 100));
        let b = next_state_sig(Some(a), 1, 900);
        assert_eq!(b, (1, 100), "unchanged: since stays");
        let c = next_state_sig(Some(b), 2, 1500);
        assert_eq!(c, (2, 1500), "changed: since resets");
        let d = next_state_sig(Some(c), 1, 2000);
        assert_eq!(d, (1, 2000), "back to an older signature is still a change");
    }

    #[test]
    fn state_sig_ignores_the_selected_skill_only() {
        let k: screen::ScreenKey = (1, [10, 20, 255, 255], [5, 255, 255, 255], 3, 0);
        let mut sel = k;
        sel.4 = 2;
        assert_eq!(state_sig(&k, Some(7)), state_sig(&sel, Some(7)));
        let mut hp = k;
        hp.1[0] = 11;
        assert_ne!(state_sig(&k, Some(7)), state_sig(&hp, Some(7)));
        let mut actor = k;
        actor.3 = 2;
        assert_ne!(state_sig(&k, Some(7)), state_sig(&actor, Some(7)));
        assert_ne!(state_sig(&k, Some(7)), state_sig(&k, Some(8)));
    }

    #[test]
    fn appended_fields_keep_a_nested_object_closed() {
        let l = append_json_fields("{\"a\":1}", ",\"t\":{\"x\":2}");
        let l = append_json_fields(&l, ",\"b\":3");
        let v: serde_json::Value = serde_json::from_str(&l).unwrap();
        assert_eq!(v["a"], 1);
        assert_eq!(v["t"]["x"], 2);
        assert_eq!(v["b"], 3);
    }

    #[test]
    fn heartbeat_line_is_json_with_slot_and_screen() {
        let l = heartbeat_line(
            1_797_000_000_000,
            Some(1),
            "combat",
            true,
            Some((true, 120)),
            Some(1_796_999_999_000),
            true,
            false,
        );
        let v: serde_json::Value = serde_json::from_str(&l).unwrap();
        assert_eq!(v["act_live"], false);
        assert_eq!(v["kind"], "heartbeat");
        assert_eq!(v["profile"], 1);
        assert_eq!(v["screen"], "combat");
        assert_eq!(v["slot_live"], true);
        assert_eq!(v["agree"], true);
        assert_eq!(v["agree_age_ms"], 120);
        assert_eq!(v["raid_mtime_ms"], 1_796_999_999_000u64);
        assert_eq!(v["panel_visible"], true);
        assert!(v["pid"].as_u64().is_some());
        let v: serde_json::Value = serde_json::from_str(&heartbeat_line(
            1, None, "none", false, None, None, false, false,
        ))
        .unwrap();
        assert!(v["profile"].is_null());
        assert_eq!(v["agree"], false);
        assert!(v["agree_age_ms"].is_null());
    }

    /// Review A3 / mutation M5 of PR #86, through the real `frame_inner`:
    /// a request is marked shown only when the frame the renderer drew
    /// contains the confirm text. A model that lists the note but whose
    /// layout dropped it (60 notes ahead of it) does not count; the same
    /// note in a short list does.
    #[test]
    fn frame_inner_marks_the_request_shown_only_when_the_frame_drew_the_confirm_text() {
        use dd_app::actwire::{ActMode, testing};
        let (mut s, dir, w, _stop) = f10_session("m5", false);
        let testing::TestRig { ctl, remote, .. } = testing::build(ActMode::Live, false);
        s.set_act(ctl);
        s.visible = true;
        s.popup_view = false;
        s.model = dd_ui::HudModel::empty();
        s.model.badges = Some(vec![dd_ui::model::Highlight {
            anchor: dd_ui::AnchorId::PassButton,
            rank: 1,
            prob: Some(0.30),
            pct: Some(30),
            badge: true,
        }]);
        let run = testing::open_run_gate();
        s.act.as_mut().unwrap().offer(testing::pass_input(30));
        let pending = |s: &Session| s.act.as_ref().unwrap().confirm_pending();
        // Run until the gate asked for the user's F9 (the badge was drawn
        // for its dwell by real frames, the text is not in the model yet).
        for _ in 0..200 {
            remote.beat();
            let act = s.act.as_mut().unwrap();
            act.note_screen(Some((screen::Context::Combat, None, Instant::now())));
            act.tick(&run);
            if pending(&s) {
                break;
            }
            assert!(!s.frame_inner(1280, 720, 96).is_empty());
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(pending(&s), "no confirm request was made");
        // The model lists the confirm note, but 60 notes ahead of it push it
        // out of the panel: the frame does not show it, so nothing is shown.
        s.model.notes = (0..60).map(|_| "note-demo".into()).collect();
        s.model.notes.push("act-confirm".into());
        assert!(!s.frame_inner(1280, 720, 96).is_empty());
        assert!(
            pending(&s),
            "marked shown although the frame did not draw it"
        );
        // Now the note is in the panel: shown.
        s.model.notes = vec!["act-confirm".into()];
        assert!(!s.frame_inner(1280, 720, 96).is_empty());
        assert!(!pending(&s), "the drawn confirm text did not count");
        cleanup(&dir, &w);
    }

    /// Review A3 of PR #86: the confirm text counts only when the frame drew it.
    #[test]
    fn the_confirm_text_counts_only_when_the_frame_drew_it() {
        let keys = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert!(presented_confirm_text(&keys(&["x", "act-confirm"])));
        assert!(presented_confirm_text(&keys(&["act-confirm-auto"])));
        assert!(!presented_confirm_text(&keys(&["act-would-click", "x"])));
        // a panel that was not drawn, or notes the layout dropped: no keys
        assert!(!presented_confirm_text(&[]));
    }

    /// Review A-e / A-a of PR #86: `act_live` comes from the `--act` flag for
    /// the whole process lifetime (no controller is installed here at all),
    /// and then every helper-readable gate is closed in the same heartbeat
    /// line: slot_live, agree, first_click_ok, popup_dismiss_ok, the walk
    /// gate and the box fields. A dry run leaves them as they were.
    #[test]
    fn act_live_follows_the_flag_not_the_controller_and_closes_every_helper_gate() {
        for (tag, extra, live) in [
            ("acte-live", vec!["--overlay", "--act"], true),
            ("acte-dry", vec!["--overlay", "--act-dry-run"], false),
            ("acte-off", vec![], false),
        ] {
            let (mut s, dir) = scratch_session_with(tag, &extra);
            assert!(s.act.is_none(), "no controller in this test");
            s.visible = true;
            // a presented frame with a drawn box (the box_* fields would
            // carry its number when open), made by the real frame path
            s.model.actions = vec![dd_ui::HudAction {
                label: "action-pass".into(),
                prob: Some(1.0),
                reason: None,
                highlights: Vec::new(),
                pct: Some(100),
                confirm: false,
            }];
            assert!(!s.frame_inner(1280, 720, 96).is_empty());
            s.last_heartbeat = None;
            s.heartbeat();
            let hb = last_heartbeat(&dir);
            assert_eq!(hb["act_live"], live, "{tag}: {hb}");
            if !live {
                assert_eq!(hb["box_view"], "combat", "{tag}: {hb}");
                assert_eq!(hb["box_rows"], 1, "{tag}: {hb}");
            }
            if live {
                assert_eq!(hb["slot_live"], false, "{hb}");
                assert_eq!(hb["agree"], false, "{hb}");
                assert_eq!(hb["first_click_ok"], false, "{hb}");
                assert_eq!(hb["popup_dismiss_ok"], false, "{hb}");
                assert_eq!(hb["walk_step_ok"], false, "{hb}");
                for (k, list) in [
                    ("first_click_blockers", &hb["first_click_blockers"]),
                    ("popup_blockers", &hb["popup_blockers"]),
                    ("walk_blockers", &hb["walk_blockers"]),
                ] {
                    assert!(
                        list.as_array()
                            .unwrap()
                            .contains(&serde_json::json!("act_live")),
                        "{k}: {hb}"
                    );
                }
                for k in [
                    "box_view", "box_ms", "box_pct", "box_sum", "box_rows", "box_na",
                ] {
                    assert!(hb[k].is_null(), "{k}: {hb}");
                }
                for k in ["walk_badge_ms", "walk_badge_pct", "walk_badge_area"] {
                    assert!(hb[k].is_null(), "{k}: {hb}");
                }
            }
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    /// Review F1 of PR #86: `--act` refuses to start beside another advisor.
    #[test]
    fn another_advisor_process_is_found_by_its_pid() {
        assert!(other_advisor_pids(&[], 10).is_empty());
        assert!(other_advisor_pids(&[10], 10).is_empty());
        assert_eq!(other_advisor_pids(&[10, 11, 12], 10), vec![11, 12]);
        assert_eq!(other_advisor_pids(&[11], 10), vec![11]);
    }

    /// Security review B1 (PR #86): while the Actuator is live the line
    /// says `act_live:true` and publishes `slot_live:false` and
    /// `agree:false` even when the real values are true, so the helpers'
    /// ordinary D-061 path cannot open either.
    #[test]
    fn a_live_actuator_publishes_slot_live_and_agree_false() {
        let l = heartbeat_line(
            1_797_000_000_000,
            Some(1),
            "combat",
            true,
            Some((true, 120)),
            Some(1_796_999_999_000),
            true,
            true,
        );
        let v: serde_json::Value = serde_json::from_str(&l).unwrap();
        assert_eq!(v["act_live"], true);
        assert_eq!(v["slot_live"], false, "{l}");
        assert_eq!(v["agree"], false, "{l}");
        assert!(v["agree_age_ms"].is_null(), "{l}");
        assert_eq!(v["screen"], "combat");
    }

    /// Review P15-B3 (third round): the user plays profile_0 with the same
    /// classes in the same ranks at full HP, so the party check alone would
    /// pass; the watched profile_1's raid file was last written before the
    /// battle on screen began, so the slot is not live and input is refused.
    #[test]
    fn same_looking_party_in_another_profile_is_refused_by_the_raid_write_time() {
        let full = [(1.0, 1.0); 4];
        assert!(party_agrees(4, 4, &full, true, Some(true)));
        let battle_seen = 1_797_000_100_000u128;
        let old_write = Some(battle_seen - 60_000);
        assert!(!slot_live_in_combat(
            true,
            true,
            old_write,
            Some(battle_seen)
        ));
        // Written when this battle started (within the slack) or later: live.
        assert!(slot_live_in_combat(
            true,
            true,
            Some(battle_seen - 1_500),
            Some(battle_seen)
        ));
        assert!(slot_live_in_combat(
            true,
            true,
            Some(battle_seen + 4_000),
            Some(battle_seen)
        ));
        // Fail closed: no battle on screen, save not in battle, unknown times.
        assert!(!slot_live_in_combat(
            false,
            true,
            Some(battle_seen),
            Some(battle_seen)
        ));
        assert!(!slot_live_in_combat(
            true,
            false,
            Some(battle_seen),
            Some(battle_seen)
        ));
        assert!(!slot_live_in_combat(true, true, None, Some(battle_seen)));
        assert!(!slot_live_in_combat(true, true, Some(battle_seen), None));
    }

    /// Review P15-B3 scenario: the user loads profile_0, plays into a
    /// battle and walks away while the advisor still watches profile_1. The
    /// party on screen is not the watched slot's, so `agree` is false.
    #[test]
    fn party_agreement_needs_count_hp_and_a_learned_portrait_in_battle() {
        let same = [(0.5, 0.52), (1.0, 1.0), (0.3, 0.28), (0.9, 0.95)];
        assert!(party_agrees(4, 4, &same, true, Some(true)));
        assert!(party_agrees(4, 4, &same, false, None));
        // Other party: an unknown portrait, a different hero count, HP far off.
        assert!(!party_agrees(4, 4, &same, true, Some(false)));
        assert!(!party_agrees(4, 4, &same, true, None));
        assert!(!party_agrees(3, 4, &same[..3], false, None));
        let other = [(0.5, 0.9), (1.0, 1.0), (0.3, 0.28), (0.9, 0.95)];
        assert!(!party_agrees(4, 4, &other, false, None));
        assert!(!party_agrees(0, 0, &[], false, None));
    }

    #[test]
    fn out_dir_in_a_working_tree_must_be_under_logs_and_never_use_dotdot() {
        let root = std::env::temp_dir().join(format!("dd-app-outdir-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("repo/.git")).unwrap();
        let game = PathBuf::new();
        assert!(check_out_dir(&root.join("repo/src/out"), None, &game).is_err());
        assert!(check_out_dir(&root.join("repo/logs/advice"), None, &game).is_ok());
        assert!(check_out_dir(&root.join("repo/crates/x/logs/a"), None, &game).is_ok());
        assert!(check_out_dir(&root.join("elsewhere/out"), None, &game).is_ok());
        assert!(check_out_dir(&root.join("repo/logs/../src"), None, &game).is_err());
        // A save slot (by path) is refused.
        let slot = root.join("userdata/1/262060/remote/profile_1");
        std::fs::create_dir_all(&slot).unwrap();
        assert!(check_out_dir(&slot.join("logs"), Some(&slot), &game).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }
    /// A session around empty game data and a scratch out-dir, for tests of
    /// the overlay state machine (no game, no save folder).
    fn scratch_session(tag: &str) -> (Session, PathBuf) {
        scratch_session_with(tag, &[])
    }

    fn scratch_session_with(tag: &str, extra: &[&str]) -> (Session, PathBuf) {
        let dir = std::env::temp_dir().join(format!("dd-app-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let args = parse(
            [
                "--save-dir",
                "X:/s/profile_1",
                "--locale",
                "en",
                "--out-dir",
                dir.to_str().unwrap(),
            ]
            .iter()
            .chain(extra)
            .map(|s| s.to_string()),
        )
        .unwrap();
        let content = Content::from_game_data(&dd_data::GameData::default(), SimRules::fallback());
        (Session::with_content(&args, content).unwrap(), dir)
    }

    fn popup_read() -> ScreenRead {
        ScreenRead {
            context: screen::Context::Popup,
            hero_hp: [None; 4],
            enemy_hp: [None; 4],
            acting_hero_rank: None,
            selected_slot: None,
            selection_unknown: false,
            portrait: None,
            popup_button: Some(screen::PopupButton::Close),
        }
    }

    /// A save written outside a battle (what the profile holds while a
    /// tutorial popup covers the dungeon).
    fn idle_save() -> live::WatchedSnapshot {
        live::WatchedSnapshot {
            snapshot: dd_save::views::BattleSnapshot {
                status: dd_save::views::SnapshotStatus::NotInBattle,
                round: None,
                current_turn: None,
                before_turn_save: None,
                party_surprised: None,
                monsters_surprised: None,
                retreat_attempts: None,
                round_stall_count: None,
                torchlight: None,
                inventory: None,
                heroes: Vec::new(),
                enemies: Vec::new(),
                initiative: Vec::new(),
                raid_build: None,
                roster_build: None,
                issues: Vec::new(),
                game_mode: None,
            },
            raid_mtime_ms: Some(unix_ms().saturating_sub(60_000)),
        }
    }

    /// Live run 2026-12-13 (advisor started while a tutorial popup was up):
    /// `popup_badge_ms` stayed null and `panel_visible` false because the
    /// first save snapshot (advise) hid the overlay and replaced the popup
    /// model after the screen reader had set them; the unchanged popup
    /// reading never re-asserted them. A popup read with no battle must
    /// reach a presented badge whichever of the two arrives first.
    #[test]
    fn a_popup_badge_is_presented_and_its_clock_runs_with_no_battle() {
        for save_first in [false, true] {
            let (mut s, dir) = scratch_session(if save_first { "pa" } else { "pb" });
            let mut order = vec!["screen", "save", "screen"];
            if save_first {
                order = vec!["save", "screen", "screen"];
            }
            for what in order {
                if what == "screen" {
                    s.on_screen(popup_read(), Instant::now(), Vec::new());
                } else {
                    s.on_snapshot(idle_save());
                }
            }
            assert!(s.visible && s.popup_view, "save_first={save_first}");
            let frame = s.frame(1280, 720, 96);
            assert!(!frame.is_empty(), "overlay frame, save_first={save_first}");
            assert_eq!(
                s.presented_badges,
                vec![dd_ui::AnchorId::PopupDismissClose],
                "save_first={save_first}"
            );
            assert!(
                s.popup_display.badge_since.is_some(),
                "badge clock, save_first={save_first}"
            );
            // The heartbeat reports the clock and a visible panel layer.
            s.heartbeat();
            let log = std::fs::read_to_string(dir.join("advice.jsonl")).unwrap();
            let hb: serde_json::Value = log
                .lines()
                .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
                .rfind(|v| v["kind"] == "heartbeat")
                .expect("a heartbeat line");
            assert_eq!(hb["screen"], "popup");
            assert_eq!(hb["panel_visible"], true, "save_first={save_first}");
            assert!(hb["popup_badge_ms"].is_u64(), "{hb}");
            drop(s);
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    /// The popup only keeps the overlay while it is on screen: when the
    /// battle (or anything else) is back, a save snapshot decides again.
    #[test]
    fn a_save_snapshot_still_decides_visibility_off_the_popup() {
        let (mut s, dir) = scratch_session("pc");
        s.on_screen(popup_read(), Instant::now(), Vec::new());
        assert!(s.visible);
        let mut r = popup_read();
        r.context = screen::Context::Unknown;
        r.popup_button = None;
        s.on_screen(r, Instant::now(), Vec::new());
        assert!(!s.visible && !s.popup_view);
        let _ = std::fs::remove_dir_all(&dir);
    }

    // ---- the ranked-action box on every recognised screen -------------------

    fn dungeon_read() -> ScreenRead {
        ScreenRead {
            context: screen::Context::DungeonExplore,
            popup_button: None,
            ..popup_read()
        }
    }

    fn unknown_read() -> ScreenRead {
        ScreenRead {
            context: screen::Context::Unknown,
            popup_button: None,
            ..popup_read()
        }
    }

    fn walk_plan_3() -> dd_app::walk_plan::WalkPlan {
        use dd_app::walk_plan::{Objective, WalkCandidate, WalkPlan};
        WalkPlan {
            objective: Objective::ExploreFrontier,
            target: 9,
            target_name: "rooT".into(),
            candidates: [("corE", 0.5f32), ("rooB", 0.3), ("coBF", 0.2)]
                .iter()
                .enumerate()
                .map(|(i, (n, p))| WalkCandidate {
                    area: i as i32,
                    name: (*n).into(),
                    cost: 4,
                    prob: *p,
                })
                .collect(),
            objective_unmodeled: false,
        }
    }

    /// Live run 2026-12-15 (`screen=dungeon_explore`, `walk_best=corE`,
    /// `walk_plan_pct=100`, `walk_badge_ms=null`, no box on screen): the walk
    /// box was set when the dungeon was read, then the next save arriving
    /// (the raid file is written while walking) replaced the model with a
    /// hidden combat model, and the unchanged dungeon reading never put the
    /// box back. A save in any order must leave the box on screen, and the
    /// frame that is drawn must feed the heartbeat.
    #[test]
    fn a_save_arriving_on_the_dungeon_screen_keeps_the_walk_box_on_screen() {
        for order in [
            vec!["screen", "save", "screen", "frame"],
            vec!["save", "screen", "frame", "save", "screen", "frame"],
            vec!["screen", "frame", "save", "frame", "screen", "frame"],
        ] {
            let (mut s, dir) = scratch_session("wb");
            s.walk
                .install_plan(Ok(walk_plan_3()), unix_ms().saturating_sub(500));
            let mut hash = 0u64;
            for what in &order {
                match *what {
                    "screen" => {
                        s.on_screen(dungeon_read(), Instant::now(), Vec::new());
                    }
                    "save" => {
                        // A different save each time, as the game writes them.
                        let mut w = idle_save();
                        hash += 1;
                        w.snapshot.round = Some(hash as i32);
                        s.on_snapshot(w);
                    }
                    _ => {
                        let f = s.frame(1280, 720, 96);
                        assert!(!f.is_empty(), "overlay frame, order {order:?}");
                    }
                }
            }
            assert!(s.visible && s.walk.view, "order {order:?}");
            assert_eq!(s.current_view(), dd_app::hudbox::View::Walk);
            assert_eq!(s.model.actions.len(), 3, "the walk rows, order {order:?}");
            // The drawn frame feeds the clocks; the heartbeat reports the
            // number that was drawn next to the plan's number.
            let presented = s.box_drawn.clone().expect("a presented frame");
            assert_eq!(presented.rows.len(), 3);
            assert_eq!(presented.pct_sum(), 100);
            s.heartbeat();
            let hb = last_heartbeat(&dir);
            assert_eq!(hb["screen"], "dungeon_explore");
            assert_eq!(hb["box_view"], "walk");
            assert_eq!(hb["box_pct"], 50);
            assert_eq!(hb["box_sum"], 100);
            assert_eq!(hb["box_rows"], 3);
            assert!(hb["box_ms"].is_u64(), "{hb}");
            assert_eq!(hb["walk_plan_pct"], 50);
            assert_eq!(hb["walk_box_sum"], 100);
            // D-070: the corner box is not the badge of a click. The walk
            // anchors are unverified, so no badge sits on the target and the
            // badge fields stay empty while the box is up.
            assert!(hb["walk_badge_ms"].is_null(), "{hb}");
            assert!(hb["walk_badge_pct"].is_null(), "{hb}");
            let blockers = hb["walk_blockers"].to_string();
            assert!(
                blockers.contains("target_badge_not_presented"),
                "{blockers}"
            );
            assert!(blockers.contains("badge_not_shown"), "{blockers}");
            assert_eq!(hb["walk_target"]["area"], "corE");
            // The step itself stays closed (the click target is unmeasured).
            assert_eq!(hb["walk_step_ok"], false);
            assert!(blockers.contains("target_unverified"), "{blockers}");
            drop(s);
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    /// No plan on the dungeon screen (unreadable saves): a box with the
    /// named reason and "n/a", not nothing, and no badge number.
    #[test]
    fn the_dungeon_screen_without_a_plan_shows_the_named_reason() {
        let (mut s, dir) = scratch_session("wn");
        s.on_screen(dungeon_read(), Instant::now(), Vec::new());
        assert!(s.visible && s.walk.view);
        let f = s.frame(1280, 720, 96);
        assert!(!f.is_empty());
        let p = s.box_drawn.clone().unwrap();
        assert!(p.rows.is_empty());
        assert!(p.na_reason.as_deref().unwrap().contains("not readable"));
        s.heartbeat();
        let hb = last_heartbeat(&dir);
        assert_eq!(hb["box_view"], "walk");
        assert!(hb["box_na"].as_str().unwrap().contains("not readable"));
        assert!(hb["box_pct"].is_null() && hb["box_ms"].is_null());
        assert!(hb["walk_badge_ms"].is_null() && hb["walk_badge_pct"].is_null());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A popup shows its box with the one row at 100 %, top-left (off the
    /// close button), alongside the badge on the verified close X.
    #[test]
    fn the_popup_shows_a_box_with_its_one_row() {
        let (mut s, dir) = scratch_session("wp");
        s.on_screen(popup_read(), Instant::now(), Vec::new());
        s.on_snapshot(idle_save());
        let f = s.frame(1280, 720, 96);
        assert!(!f.is_empty());
        let p = s.box_drawn.clone().unwrap();
        assert_eq!(p.top_pct(), Some(100));
        assert_eq!(p.badge_anchors, vec![dd_ui::AnchorId::PopupDismissClose]);
        s.heartbeat();
        let hb = last_heartbeat(&dir);
        assert_eq!(hb["box_view"], "popup");
        assert_eq!(hb["box_pct"], 100);
        assert!(hb["popup_badge_ms"].is_u64());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A reading nothing recognises (town, prep, camp, menus): hidden while
    /// it flickers, then the n/a box that says no click is ranked; a save
    /// arriving does not hide it, and a recognised screen replaces it.
    #[test]
    fn an_unrecognised_screen_gets_the_na_box_after_it_is_steady() {
        let (mut s, dir) = scratch_session("wu");
        s.on_screen(unknown_read(), Instant::now(), Vec::new());
        assert!(!s.visible && !s.na_view, "a flicker shows nothing");
        s.unknown_since = Instant::now().checked_sub(Duration::from_secs(3));
        assert!(s.on_screen(unknown_read(), Instant::now(), Vec::new()));
        assert!(s.visible && s.na_view);
        s.on_snapshot(idle_save());
        assert!(s.visible && s.na_view, "a save must not hide the n/a box");
        let f = s.frame(1280, 720, 96);
        assert!(!f.is_empty());
        let p = s.box_drawn.clone().unwrap();
        assert!(p.na_reason.as_deref().unwrap().contains("not recognised"));
        s.heartbeat();
        let hb = last_heartbeat(&dir);
        assert_eq!(hb["box_view"], "not_recognised");
        assert!(hb["box_pct"].is_null());
        // A recognised screen takes over.
        s.on_screen(popup_read(), Instant::now(), Vec::new());
        assert!(!s.na_view && s.popup_view);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A session on the dungeon screen with the walk box presented once.
    fn walk_session(tag: &str) -> (Session, PathBuf) {
        let (mut s, dir) = scratch_session(tag);
        s.walk
            .install_plan(Ok(walk_plan_3()), unix_ms().saturating_sub(500));
        s.on_screen(dungeon_read(), Instant::now(), Vec::new());
        assert!(!s.frame(1280, 720, 96).is_empty());
        assert!(s.walk.box_ms().is_some());
        (s, dir)
    }

    /// Mutant killers for the presented-frame plumbing (security review A3).
    #[test]
    fn a_hidden_overlay_resets_the_walk_clock_even_when_nothing_else_does() {
        let (mut s, dir) = walk_session("mh");
        s.walk.backdate_clocks(5_000);
        // The overlay is hidden (game minimized, not in front ...): the
        // empty frame must clear the clock without `walk.clear()` running.
        s.visible = false;
        assert!(s.frame(1280, 720, 96).is_empty());
        assert_eq!(
            s.walk.box_ms(),
            None,
            "note_overlay_hidden clears the walk clock"
        );
        assert!(s.box_drawn.is_none());
        // Hidden -> popup frame -> dungeon frame: the dwell starts again.
        s.on_screen(popup_read(), Instant::now(), Vec::new());
        assert!(!s.frame(1280, 720, 96).is_empty());
        assert_eq!(s.walk.box_ms(), None, "a popup frame feeds no walk clock");
        // (leaving the dungeon forgot the plan; a real read brings it back)
        s.walk
            .install_plan(Ok(walk_plan_3()), unix_ms().saturating_sub(500));
        s.on_screen(dungeon_read(), Instant::now(), Vec::new());
        assert!(!s.frame(1280, 720, 96).is_empty());
        assert!(s.walk.box_ms().unwrap() < 1_000, "{:?}", s.walk.box_ms());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_a_frame_of_the_walk_view_feeds_the_walk_clock() {
        let (mut s, dir) = walk_session("mv");
        s.walk.backdate_clocks(5_000);
        // The walk model is still current for the walk state, but the
        // session now shows another view: that frame is not a walk frame.
        for other in ["popup", "na"] {
            s.walk.backdate_clocks(5_000);
            s.popup_view = other == "popup";
            s.na_view = other == "na";
            assert!(!s.frame(1280, 720, 96).is_empty());
            assert_eq!(s.walk.box_ms(), None, "{other} frame");
            assert!(s.box_view.is_some_and(|v| v != dd_app::hudbox::View::Walk));
            // Back on the walk view the clock runs again from zero.
            s.popup_view = false;
            s.na_view = false;
            assert!(!s.frame(1280, 720, 96).is_empty());
            assert!(s.walk.box_ms().unwrap() < 1_000);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn leaving_the_na_box_hides_the_overlay_unless_the_new_screen_shows_something() {
        let (mut s, dir) = scratch_session("ml");
        s.unknown_since = Instant::now().checked_sub(Duration::from_secs(3));
        s.on_screen(unknown_read(), Instant::now(), Vec::new());
        assert!(s.visible && s.na_view);
        // A battle reading with no save to advise from: nothing to show, so
        // the n/a box must not linger over the game.
        s.on_screen(combat_read(), Instant::now(), Vec::new());
        assert!(!s.na_view);
        assert!(
            !s.visible,
            "the n/a box must not stay up on a battle screen"
        );
        // Back to unknown and steady, then the dungeon: the walk box owns it.
        s.unknown_since = Instant::now().checked_sub(Duration::from_secs(3));
        s.on_screen(unknown_read(), Instant::now(), Vec::new());
        assert!(s.visible && s.na_view);
        s.on_screen(dungeon_read(), Instant::now(), Vec::new());
        assert!(!s.na_view && s.visible && s.walk.view);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_popup_and_na_boxes_stop_screen_copy_reads() {
        let (mut s, dir) = scratch_session("mc");
        assert!(s.screen_copy_allowed());
        s.on_screen(popup_read(), Instant::now(), Vec::new());
        assert!(!s.screen_copy_allowed(), "popup box up");
        s.on_screen(dungeon_read(), Instant::now(), Vec::new());
        assert!(
            s.screen_copy_allowed(),
            "walk box sits top-right, off the probes"
        );
        s.unknown_since = Instant::now().checked_sub(Duration::from_secs(3));
        s.on_screen(unknown_read(), Instant::now(), Vec::new());
        assert!(!s.screen_copy_allowed(), "n/a box up");
        let _ = std::fs::remove_dir_all(&dir);
    }

    // ---- D-076: the process_save anchor through the real heartbeat ----------

    /// A save-folder tree (profile_0, profile_1, profile_9), then the game
    /// process "starts" after it, then the watched slot's raid file is
    /// written after that. Returns (root, game identity, raid mtime).
    struct FirstStartWorld {
        root: PathBuf,
        game: (u32, u64),
        raid_ms: u128,
    }

    fn pause() {
        std::thread::sleep(Duration::from_millis(60));
    }

    /// `other_write_after_game_start`: another slot is written after the
    /// game started (before the advisor "starts").
    fn first_start_session(
        tag: &str,
        flag: bool,
        other_write_after_game_start: bool,
        latch: bool,
    ) -> (Session, PathBuf, FirstStartWorld) {
        let extra: &[&str] = if flag { &["--popup-first-start"] } else { &[] };
        let (mut s, dir) = scratch_session_with(tag, extra);
        let root = std::env::temp_dir().join(format!("dd-app-fs-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for p in ["profile_0", "profile_1", "profile_9"] {
            std::fs::create_dir_all(root.join(p)).unwrap();
            std::fs::write(root.join(p).join("persist.game.json"), b"x").unwrap();
        }
        pause();
        let game = (4242u32, unix_ms() as u64);
        pause();
        if other_write_after_game_start {
            std::fs::write(root.join("profile_9").join("persist.game.json"), b"y").unwrap();
            pause();
        }
        s.started_ms = unix_ms();
        pause();
        let raid_ms = unix_ms();
        pause();
        // The shipped latch is false; these tests exercise the path as it
        // will behave once the latch is flipped.
        s.first_start_latch = latch;
        s.slot_root = Some(root.clone());
        s.started_at = Instant::now()
            .checked_sub(Duration::from_secs(60))
            .unwrap_or_else(Instant::now);
        let mut save = idle_save();
        save.raid_mtime_ms = Some(raid_ms);
        s.on_snapshot(save);
        s.on_screen(popup_read(), Instant::now(), Vec::new());
        assert!(!s.frame(1280, 720, 96).is_empty());
        (
            s,
            dir,
            FirstStartWorld {
                root,
                game,
                raid_ms,
            },
        )
    }

    /// One heartbeat with a fresh popup reading and a fresh process read;
    /// returns the heartbeat line.
    fn fs_beat(
        s: &mut Session,
        dir: &Path,
        w: &FirstStartWorld,
        read: ScreenRead,
    ) -> serde_json::Value {
        s.set_game_identity(Some(w.game));
        s.on_screen(read, Instant::now(), Vec::new());
        // The badge has been presented for 2 s (the renderer clock is real
        // time; the test does not wait).
        if s.popup_view {
            s.popup_display.badge_since = Instant::now().checked_sub(Duration::from_secs(2));
        }
        s.last_heartbeat = None;
        s.heartbeat();
        let log = std::fs::read_to_string(dir.join("advice.jsonl")).unwrap();
        log.lines()
            .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
            .rfind(|v| v["kind"] == "heartbeat")
            .expect("a heartbeat line")
    }

    fn cleanup(dir: &Path, w: &FirstStartWorld) {
        let _ = std::fs::remove_dir_all(dir);
        let _ = std::fs::remove_dir_all(&w.root);
    }

    #[test]
    fn the_process_save_anchor_opens_the_popup_gate_after_15_stable_heartbeats() {
        let (mut s, dir, w) = first_start_session("fsa", true, false, true);
        assert!(w.raid_ms > u128::from(w.game.1));
        for k in 1..=15u32 {
            let hb = fs_beat(&mut s, &dir, &w, popup_read());
            assert_eq!(hb["screen"], "popup");
            assert_eq!(hb["popup_first_start_enabled"], true);
            if k < 15 {
                assert_eq!(hb["popup_dismiss_ok"], false, "heartbeat {k}: {hb}");
                assert!(hb["popup_anchor_kind"].is_null(), "heartbeat {k}");
                assert_eq!(hb["popup_first_start_stable"], k, "heartbeat {k}");
            } else {
                assert_eq!(hb["popup_dismiss_ok"], true, "{hb}");
                assert_eq!(hb["popup_anchor_kind"], "process_save");
                assert_eq!(hb["popup_blockers"], serde_json::json!([]));
                assert_eq!(hb["popup_first_start_blockers"], serde_json::json!([]));
                assert_eq!(hb["popup_game_pid"], w.game.0);
                assert_eq!(hb["popup_game_start_ms"], w.game.1);
                assert_eq!(hb["popup_first_start_quiet_since_ms"], w.game.1);
                assert_eq!(hb["raid_mtime_ms"], w.raid_ms as u64);
                assert!(hb["popup_anchor_ms"].is_u64());
                assert_eq!(hb["popup_button"]["name"], "popup_dismiss_close");
            }
        }
        cleanup(&dir, &w);
    }

    /// D-081 helpers: a session whose F10 listener "runs" and whose STOP
    /// file path is a scratch file (absent unless a test creates it).
    fn f10_session(
        tag: &str,
        other_write_after_game_start: bool,
    ) -> (Session, PathBuf, FirstStartWorld, PathBuf) {
        let (mut s, dir, w) = first_start_session(tag, false, other_write_after_game_start, false);
        s.set_f10_listening(true);
        // The popup route is latched in the shipped build (B3): these tests
        // exercise it as it will behave once the latch is flipped.
        s.f10_popup_latch = true;
        let stop = w.root.join("STOP-file");
        let _ = std::fs::remove_file(&stop);
        s.stop_path = Some(stop.clone());
        (s, dir, w, stop)
    }

    /// One heartbeat with the game in front.
    fn f10_beat(s: &mut Session, dir: &Path, w: &FirstStartWorld) -> serde_json::Value {
        s.note_foreground(true);
        fs_beat(s, dir, w, popup_read())
    }

    /// `n` stable popup heartbeats, then returns the last line.
    fn f10_warm(s: &mut Session, dir: &Path, w: &FirstStartWorld, n: u32) -> serde_json::Value {
        let mut hb = serde_json::Value::Null;
        for _ in 0..n {
            hb = f10_beat(s, dir, w);
        }
        hb
    }

    #[test]
    fn an_f10_press_on_a_stable_popup_opens_the_popup_gate_with_anchor_f10() {
        let (mut s, dir, w, _stop) = f10_session("f10a", false);
        let hb = f10_warm(&mut s, &dir, &w, 4);
        assert_eq!(hb["f10_enabled"], true);
        assert_eq!(hb["popup_dismiss_ok"], false);
        assert!(hb["f10_grant_kind"].is_null() && hb["popup_anchor_kind"].is_null());
        // Without a press nothing opens, however long the popup stays.
        let hb = f10_warm(&mut s, &dir, &w, 6);
        assert_eq!(hb["popup_dismiss_ok"], false, "{hb}");
        assert_eq!(hb["f10_blockers"], serde_json::json!([]));
        // The press.
        s.f10_press(&dd_ui::control::StartPress::for_test(Instant::now()));
        let hb = f10_beat(&mut s, &dir, &w);
        assert_eq!(hb["popup_dismiss_ok"], true, "{hb}");
        assert_eq!(hb["popup_anchor_kind"], "f10");
        assert_eq!(hb["f10_grant_kind"], "popup");
        assert_eq!(hb["popup_blockers"], serde_json::json!([]));
        assert_eq!(hb["popup_game_pid"], w.game.0);
        assert_eq!(hb["popup_game_start_ms"], w.game.1);
        assert_eq!(hb["popup_anchor_ms"], hb["f10_press_ms"]);
        assert!(hb["f10_grant_expires_ms"].as_u64() > hb["f10_press_ms"].as_u64());
        assert!(hb["f10_last_key_ms"].is_u64());
        assert_eq!(hb["f10_quiet_since_ms"], w.game.1);
        // A repeated press does not move the grant.
        let press = hb["f10_press_ms"].clone();
        s.f10_press(&dd_ui::control::StartPress::for_test(Instant::now()));
        let hb = f10_beat(&mut s, &dir, &w);
        assert_eq!(hb["f10_press_ms"], press);
        assert_eq!(
            hb["f10_last_refusal"],
            serde_json::json!(["grant_already_live"])
        );
        assert_eq!(hb["popup_dismiss_ok"], true);
        cleanup(&dir, &w);
    }

    #[test]
    fn a_live_actuator_is_the_one_clicker_and_the_helpers_are_told_to_stand_down() {
        use dd_app::actwire::{ActMode, testing};
        let (mut s, dir, w, _stop) = f10_session("actlive", false);
        let t = testing::build(ActMode::Live, false);
        s.set_act(t.ctl);
        f10_warm(&mut s, &dir, &w, 4);
        s.f10_press(&dd_ui::control::StartPress::for_test(Instant::now()));
        let hb = f10_beat(&mut s, &dir, &w);
        // the gates are open (the controller keeps the real verdict) ...
        assert!(s.popup_verdict.is_some(), "{hb}");
        assert!(s.start.grant().is_some(), "the internal grant stays: {hb}");
        // ... but the heartbeat the PC helpers read says they must not click
        // and publishes no grant (review A6 of the PR #86 re-review)
        assert!(hb["f10_grant_kind"].is_null(), "{hb}");
        assert!(hb["f10_press_ms"].is_null(), "{hb}");
        assert_eq!(hb["popup_dismiss_ok"], false, "{hb}");
        assert_eq!(hb["first_click_ok"], false, "{hb}");
        assert!(
            hb["popup_blockers"]
                .as_array()
                .unwrap()
                .contains(&serde_json::json!("act_live")),
            "{hb}"
        );
        assert!(
            hb["first_click_blockers"]
                .as_array()
                .unwrap()
                .contains(&serde_json::json!("act_live")),
            "{hb}"
        );
        cleanup(&dir, &w);
    }

    /// Security review B1 (PR #86): with the Actuator live the published
    /// heartbeat has `act_live:true`, `slot_live:false` and `agree:false`
    /// although the session itself holds both true; without the Actuator
    /// (and in dry run) the same world publishes true.
    #[test]
    fn slot_live_and_agree_are_published_false_while_the_actuator_is_live() {
        use dd_app::actwire::{ActMode, testing};
        let open_world = |tag: &str| {
            let (mut s, dir, w) = combat_world(tag);
            // a raid write after the battle appeared on screen
            s.save.as_mut().unwrap().raid_mtime_ms = Some(unix_ms() + 10);
            s.agree = Some((true, Instant::now()));
            (s, dir, w)
        };
        for (tag, mode, live) in [
            ("b1off", None, false),
            ("b1dry", Some(ActMode::DryRun), false),
            ("b1live", Some(ActMode::Live), true),
        ] {
            let (mut s, dir, w) = open_world(tag);
            if let Some(m) = mode {
                s.set_act(testing::build(m, false).ctl);
            }
            let hb = combat_beat(&mut s, &dir, &w, true);
            assert_eq!(hb["screen"], "combat", "{hb}");
            assert_eq!(hb["act_live"], live, "{tag}: {hb}");
            assert_eq!(hb["slot_live"], !live, "{tag}: {hb}");
            assert_eq!(hb["agree"], !live, "{tag}: {hb}");
            assert_eq!(hb["agree_age_ms"].is_null(), live, "{tag}: {hb}");
            // the session's own gates keep the real values
            assert!(s.slot_live(true), "{tag}");
            assert!(s.agree.is_some_and(|(a, _)| a), "{tag}");
            cleanup(&dir, &w);
        }
    }

    #[test]
    fn a_dry_run_actuator_leaves_the_helpers_gates_alone() {
        use dd_app::actwire::{ActMode, testing};
        let (mut s, dir, w, _stop) = f10_session("actdry", false);
        let t = testing::build(ActMode::DryRun, false);
        let backend = t.backend.clone();
        s.set_act(t.ctl);
        // the popup reading already seen is read again by the controller
        s.screen_key = None;
        f10_warm(&mut s, &dir, &w, 4);
        s.f10_press(&dd_ui::control::StartPress::for_test(Instant::now()));
        let hb = f10_beat(&mut s, &dir, &w);
        assert_eq!(hb["popup_dismiss_ok"], true, "{hb}");
        // the popup's one dismiss button is on offer to the dry-run
        // controller: the HUD says what would be clicked, nothing is sent
        assert!(s.act_tick(true));
        let keys: Vec<String> = s.model.notes.iter().map(|m| m.key.to_string()).collect();
        assert!(keys.contains(&"act-mode-dry-run".to_string()), "{keys:?}");
        assert!(keys.contains(&"act-would-click".to_string()), "{keys:?}");
        assert!(s.model.notes.iter().any(|m| m.key.starts_with("act-")));
        assert!(backend.events().is_empty());
        cleanup(&dir, &w);
    }

    #[test]
    fn the_act_flags_are_off_by_default_and_need_the_overlay_and_a_slot() {
        let base = |extra: &[&str]| {
            parse(
                ["--save-dir", "/x/profile_1"]
                    .into_iter()
                    .chain(extra.iter().copied())
                    .map(String::from),
            )
        };
        assert_eq!(base(&[]).unwrap().act.mode, dd_app::actwire::ActMode::Off);
        assert!(base(&["--act"]).is_err(), "needs --overlay");
        assert!(base(&["--act-dry-run"]).is_err(), "needs --overlay");
        let a = base(&["--overlay", "--act-dry-run"]).unwrap();
        assert_eq!(a.act.mode, dd_app::actwire::ActMode::DryRun);
        let a = base(&["--overlay", "--act"]).unwrap();
        assert_eq!(a.act.mode, dd_app::actwire::ActMode::Live);
        assert!(!a.act.auto);
        assert!(
            base(&["--overlay", "--act", "--act-auto"])
                .unwrap()
                .act
                .auto
        );
        assert!(base(&["--overlay", "--act", "--act-dry-run"]).is_err());
        assert!(base(&["--overlay", "--act-auto"]).is_err());
        assert!(base(&["--overlay", "--act", "--no-screen"]).is_err());
        let once = parse(
            ["--once", "/x", "--overlay", "--act"]
                .into_iter()
                .map(String::from),
        );
        assert!(once.is_err(), "act watches a live slot, not a copy");
    }

    #[test]
    fn an_f10_press_is_refused_when_a_gate_it_does_not_satisfy_fails() {
        // (name, expected refusal) per scenario; each builds its own world.
        // 1. Another slot was written after the game started.
        let (mut s, dir, w, _stop) = f10_session("f10b", true);
        f10_warm(&mut s, &dir, &w, 4);
        s.f10_press(&dd_ui::control::StartPress::for_test(Instant::now()));
        let hb = f10_beat(&mut s, &dir, &w);
        assert!(hb["f10_grant_kind"].is_null(), "{hb}");
        assert_eq!(hb["popup_dismiss_ok"], false);
        assert_eq!(
            hb["f10_last_refusal"],
            serde_json::json!(["other_slots_not_quiet_since_game_start"])
        );
        cleanup(&dir, &w);
        // 2. The watched slot is not profile_1 (F10 on profile_0).
        let (mut s, dir, w, _stop) = f10_session("f10c", false);
        s.profile = Some(0);
        f10_warm(&mut s, &dir, &w, 4);
        s.f10_press(&dd_ui::control::StartPress::for_test(Instant::now()));
        let hb = f10_beat(&mut s, &dir, &w);
        assert!(hb["f10_grant_kind"].is_null() && hb["popup_dismiss_ok"] == false);
        assert_eq!(hb["f10_last_refusal"], serde_json::json!(["not_profile_1"]));
        cleanup(&dir, &w);
        // 3. The STOP file exists.
        let (mut s, dir, w, stop) = f10_session("f10d", false);
        std::fs::write(&stop, b"").unwrap();
        f10_warm(&mut s, &dir, &w, 4);
        s.f10_press(&dd_ui::control::StartPress::for_test(Instant::now()));
        let hb = f10_beat(&mut s, &dir, &w);
        assert!(hb["f10_grant_kind"].is_null() && hb["popup_dismiss_ok"] == false);
        assert_eq!(hb["f10_last_refusal"], serde_json::json!(["stop_file"]));
        // Removing STOP afterwards does not revive that press.
        std::fs::remove_file(&stop).unwrap();
        let hb = f10_beat(&mut s, &dir, &w);
        assert!(hb["f10_grant_kind"].is_null() && hb["popup_dismiss_ok"] == false);
        cleanup(&dir, &w);
        // 4. The game is not in front at the heartbeat.
        let (mut s, dir, w, _stop) = f10_session("f10e", false);
        f10_warm(&mut s, &dir, &w, 4);
        s.f10_press(&dd_ui::control::StartPress::for_test(Instant::now()));
        s.foreground = Some((false, Instant::now()));
        s.set_game_identity(Some(w.game));
        s.on_screen(popup_read(), Instant::now(), Vec::new());
        s.last_heartbeat = None;
        s.heartbeat();
        let hb = last_heartbeat(&dir);
        assert!(hb["f10_grant_kind"].is_null());
        assert!(
            hb["f10_last_refusal"]
                .to_string()
                .contains("game_not_foreground")
        );
        cleanup(&dir, &w);
        // 5. An unstable reading (only 3 beats before the press).
        let (mut s, dir, w, _stop) = f10_session("f10f", false);
        f10_warm(&mut s, &dir, &w, 2);
        s.f10_press(&dd_ui::control::StartPress::for_test(Instant::now()));
        let hb = f10_beat(&mut s, &dir, &w);
        assert!(hb["f10_grant_kind"].is_null());
        assert_eq!(
            hb["f10_last_refusal"],
            serde_json::json!(["screen_unstable"])
        );
        cleanup(&dir, &w);
        // 6. A popup with no known button.
        let (mut s, dir, w, _stop) = f10_session("f10g", false);
        let none_btn = ScreenRead {
            popup_button: None,
            ..popup_read()
        };
        for _ in 0..4 {
            s.note_foreground(true);
            fs_beat(&mut s, &dir, &w, none_btn);
        }
        s.f10_press(&dd_ui::control::StartPress::for_test(Instant::now()));
        s.note_foreground(true);
        let hb = fs_beat(&mut s, &dir, &w, none_btn);
        assert!(hb["f10_grant_kind"].is_null() && hb["popup_dismiss_ok"] == false);
        assert!(
            hb["f10_last_refusal"]
                .to_string()
                .contains("popup_button_unknown_or_unverified")
        );
        cleanup(&dir, &w);
    }

    /// A combat world in which every D-064/D-065 first-click gate is open
    /// (review S2): profile_1 watched, uptime 60 s, the battle screen for
    /// five heartbeats, the strict party check passing and stable, the save
    /// in battle and older than the battle, the raid file recent, every other
    /// slot quiet, the first battle of the run; the combat HUD shows a ranked
    /// row and a badge presented for 2 s. Returns the session and a function
    /// to run one heartbeat with `party_ok` (false closes `party_mismatch`).
    fn combat_world(tag: &str) -> (Session, PathBuf, FirstStartWorld) {
        let (mut s, dir, w, _stop) = f10_session(tag, false);
        let mut save = idle_save();
        save.snapshot.status = dd_save::views::SnapshotStatus::Live;
        save.raid_mtime_ms = Some(w.raid_ms);
        s.save = Some(save);
        s.visible = true;
        s.popup_view = false;
        s.model.actions = vec![dd_ui::HudAction {
            label: "action-pass".into(),
            prob: Some(1.0),
            reason: None,
            highlights: Vec::new(),
            pct: Some(100),
            confirm: false,
        }];
        s.combat_badge_since = Instant::now().checked_sub(Duration::from_secs(2));
        pause();
        let seen = unix_ms();
        s.battle_seen_ms = Some(seen);
        s.first_battle_ms = Some(seen);
        (s, dir, w)
    }

    fn combat_read() -> ScreenRead {
        ScreenRead {
            context: screen::Context::Combat,
            popup_button: None,
            ..popup_read()
        }
    }

    fn combat_beat(
        s: &mut Session,
        dir: &Path,
        w: &FirstStartWorld,
        party_ok: bool,
    ) -> serde_json::Value {
        s.set_game_identity(Some(w.game));
        s.screen = Some((combat_read(), Instant::now()));
        s.state_sig = Some((7, unix_ms()));
        s.first_party = Some((party_ok, Instant::now()));
        s.first_party_sig = Some(vec![50, 50, 50, 50, 1]);
        s.note_foreground(true);
        s.last_heartbeat = None;
        s.heartbeat();
        last_heartbeat(dir)
    }

    #[test]
    fn with_every_d064_gate_open_the_first_click_waits_for_f10_and_a_press_opens_it() {
        let (mut s, dir, w) = combat_world("f10j");
        let mut hb = serde_json::Value::Null;
        for _ in 0..6 {
            hb = combat_beat(&mut s, &dir, &w, true);
        }
        // No press: the D-064 gates are open, the F10 blocker is the only one.
        assert_eq!(hb["screen"], "combat");
        assert_eq!(hb["first_click_needs_f10"], true);
        assert_eq!(hb["first_click_ok"], false, "{hb}");
        assert_eq!(
            hb["first_click_blockers"],
            serde_json::json!(["f10_not_pressed"])
        );
        assert!(hb["f10_grant_kind"].is_null());
        assert_eq!(hb["f10_blockers"], serde_json::json!([]), "ready: {hb}");
        // The press: a combat grant and an open first click.
        s.f10_press(&dd_ui::control::StartPress::for_test(Instant::now()));
        let hb = combat_beat(&mut s, &dir, &w, true);
        assert_eq!(hb["f10_grant_kind"], "combat", "{hb}");
        assert_eq!(hb["first_click_ok"], true, "{hb}");
        assert_eq!(hb["first_click_blockers"], serde_json::json!([]));
        assert!(hb["f10_press_ms"].is_u64() && hb["f10_quiet_since_ms"] == w.game.1);
        // A combat grant never anchors a popup.
        assert!(hb["popup_anchor_kind"].is_null());
        assert_eq!(hb["popup_dismiss_ok"], false);
        // --auto-first-click is the old behaviour (open without a press).
        let (mut s2, dir2, w2) = combat_world("f10k");
        s2.auto_first_click = true;
        let mut hb = serde_json::Value::Null;
        for _ in 0..6 {
            hb = combat_beat(&mut s2, &dir2, &w2, true);
        }
        assert_eq!(hb["first_click_needs_f10"], false);
        assert_eq!(hb["first_click_ok"], true, "{hb}");
        cleanup(&dir, &w);
        cleanup(&dir2, &w2);
    }

    /// Review A1 of the PR #86 re-review: with every D-064 gate open and the
    /// F10 press given, the first-click verdict is open for the Actuator's own
    /// run gate, but the heartbeat the PC helpers read says closed (act_live
    /// blocker): two clickers never act (kills the unmasked-verdict mutant).
    #[test]
    fn an_open_first_click_verdict_is_published_closed_while_act_is_live() {
        let (mut s, dir, w) = combat_world("f10act");
        s.act_requested_live = true;
        let mut hb = serde_json::Value::Null;
        for _ in 0..6 {
            hb = combat_beat(&mut s, &dir, &w, true);
        }
        s.f10_press(&dd_ui::control::StartPress::for_test(Instant::now()));
        let hb2 = combat_beat(&mut s, &dir, &w, true);
        // the Actuator's own gate keeps the real verdict ...
        assert!(
            s.first_click_verdict.is_some_and(|(ok, _)| ok),
            "internal verdict open: {hb2}"
        );
        // ... the published one is closed, with the stand-down blocker
        assert_eq!(hb2["act_live"], true, "{hb2}");
        assert_eq!(hb2["first_click_ok"], false, "{hb2}");
        assert!(
            hb2["first_click_blockers"].to_string().contains("act_live"),
            "{hb2}"
        );
        assert_eq!(hb["first_click_ok"], false);
        // review A6: no grant a helper could read (the same press gives a
        // "combat" grant in the test above, without --act)
        for k in [
            "f10_grant_kind",
            "f10_press_ms",
            "f10_grant_expires_ms",
            "f10_quiet_since_ms",
            "f10_last_press_ms",
            "f10_last_key_ms",
        ] {
            assert!(hb2[k].is_null(), "{k}: {hb2}");
        }
        assert_eq!(hb2["f10_enabled"], false, "{hb2}");
        cleanup(&dir, &w);
    }

    #[test]
    fn a_press_never_opens_a_closed_d064_gate() {
        let (mut s, dir, w) = combat_world("f10l");
        for _ in 0..6 {
            combat_beat(&mut s, &dir, &w, false);
        }
        s.f10_press(&dd_ui::control::StartPress::for_test(Instant::now()));
        let hb = combat_beat(&mut s, &dir, &w, false);
        assert!(hb["f10_grant_kind"].is_null(), "{hb}");
        assert_eq!(hb["first_click_ok"], false);
        let b = hb["first_click_blockers"].to_string();
        assert!(
            b.contains("party_mismatch") && b.contains("f10_not_pressed"),
            "{b}"
        );
        assert_eq!(
            hb["f10_last_refusal"],
            serde_json::json!(["first_click_gates_closed"])
        );
        cleanup(&dir, &w);
    }

    #[test]
    fn the_popup_route_is_latched_by_default_and_the_heartbeat_says_so() {
        // Latch closed (the shipped state): a perfect popup gets no grant.
        let (mut s, dir, w, _stop) = f10_session("f10m", false);
        s.f10_popup_latch = dd_app::start::POPUP_F10_ANCHOR_LATCH;
        assert!(s.f10_popup_latch == std::hint::black_box(false));
        f10_warm(&mut s, &dir, &w, 5);
        s.f10_press(&dd_ui::control::StartPress::for_test(Instant::now()));
        let hb = f10_beat(&mut s, &dir, &w);
        assert_eq!(hb["f10_popup_latched"], true);
        assert!(hb["f10_grant_kind"].is_null() && hb["popup_anchor_kind"].is_null());
        assert_eq!(hb["popup_dismiss_ok"], false);
        assert_eq!(
            hb["f10_last_refusal"],
            serde_json::json!(["popup_route_latched"])
        );
        cleanup(&dir, &w);
        // Open (tests only): the heartbeat reports it.
        let (mut s, dir, w, _stop) = f10_session("f10n", false);
        let hb = f10_beat(&mut s, &dir, &w);
        assert_eq!(hb["f10_popup_latched"], false);
        cleanup(&dir, &w);
    }

    #[test]
    fn the_other_slot_listing_stops_at_the_d064_expiry() {
        let (_s, dir, w, _stop) = f10_session("f10q", false);
        let since = u128::from(w.game.1);
        // Before the expiry the quiet answer is the real listing's.
        assert!(other_slots_quiet_before_expiry(
            &w.root,
            since,
            FIRST_CLICK_EXPIRES_MS - 1
        ));
        // At and after it nothing is listed: not quiet, so gates fail closed.
        assert!(!other_slots_quiet_before_expiry(
            &w.root,
            since,
            FIRST_CLICK_EXPIRES_MS
        ));
        assert!(!other_slots_quiet_before_expiry(
            &w.root,
            since,
            FIRST_CLICK_EXPIRES_MS + 86_400_000
        ));
        // One expiry for all trial rules.
        assert_eq!(FIRST_CLICK_EXPIRES_MS, dd_app::start::F10_EXPIRES_MS);
        assert_eq!(FIRST_CLICK_EXPIRES_MS, dd_app::slot_quiet::D064_EXPIRES_MS);
        assert_eq!(FIRST_CLICK_EXPIRES_MS, dd_app::popup::POPUP_EXPIRES_MS);
        cleanup(&dir, &w);
    }

    #[test]
    fn every_other_slot_listing_in_the_binary_is_expiry_gated() {
        // The production half of this file calls the listing in exactly
        // three places: the helper (expiry inside), the D-076 first-start
        // tracker (`first_start_listing_allowed` has the expiry) and the F10
        // tracker (`need_quiet` has it). Any further call must be added here
        // together with its expiry gate.
        // The checkout may use CRLF line ends (Windows CI).
        let src = include_str!("main.rs").replace("\r\n", "\n");
        let prod = &src[..src.find("#[cfg(test)]\nmod tests").expect("test module")];
        assert_eq!(prod.matches("slot_quiet::other_slots_quiet(").count(), 3);
        assert!(
            prod.contains(
                "let need_quiet = on_start_screen && now < dd_app::start::F10_EXPIRES_MS;"
            )
        );
        assert!(prod.contains(
            "now_ms < FIRST_CLICK_EXPIRES_MS\n        && dd_app::slot_quiet::other_slots_quiet("
        ));
        assert!(prod.contains("let fs_quiet = fs_listing\n"));
    }

    #[test]
    fn the_f10_status_line_names_the_slot_and_follows_the_grant_and_refusals() {
        let (mut s, dir, w) = combat_world("f10o");
        let note = |s: &Session| {
            s.model
                .notes
                .iter()
                .find(|m| m.key.starts_with("f10-"))
                .cloned()
        };
        for _ in 0..6 {
            combat_beat(&mut s, &dir, &w, true);
        }
        // Ready only without blockers, and it names the watched slot.
        let ready = note(&s).expect("ready note");
        assert_eq!(ready.key, "f10-ready");
        assert_eq!(ready.args, vec![("slot", "profile_1".to_string())]);
        // Not ready while something blocks a press (party mismatch).
        combat_beat(&mut s, &dir, &w, false);
        assert!(note(&s).is_none(), "{:?}", note(&s));
        for _ in 0..6 {
            combat_beat(&mut s, &dir, &w, true);
        }
        assert_eq!(
            note(&s).map(|m| m.key.to_string()),
            Some("f10-ready".into())
        );
        // A press: granted.
        s.f10_press(&dd_ui::control::StartPress::for_test(Instant::now()));
        combat_beat(&mut s, &dir, &w, true);
        assert_eq!(
            note(&s).map(|m| m.key.to_string()),
            Some("f10-granted".into())
        );
        // The notes are replaced, never stacked.
        combat_beat(&mut s, &dir, &w, true);
        assert_eq!(
            s.model
                .notes
                .iter()
                .filter(|m| m.key.starts_with("f10-"))
                .count(),
            1
        );
        // A refused press shows its reason (here: the STOP file).
        let (mut s2, dir2, w2) = combat_world("f10p");
        let stop = s2.stop_path.clone().unwrap();
        for _ in 0..6 {
            combat_beat(&mut s2, &dir2, &w2, true);
        }
        std::fs::write(&stop, b"").unwrap();
        s2.f10_press(&dd_ui::control::StartPress::for_test(Instant::now()));
        combat_beat(&mut s2, &dir2, &w2, true);
        assert_eq!(
            note(&s2).map(|m| m.key.to_string()),
            Some("f10-refused-stop-file".into())
        );
        // No listener or --auto-first-click: no note at all.
        std::fs::remove_file(&stop).unwrap();
        s2.set_f10_listening(false);
        let hb = combat_beat(&mut s2, &dir2, &w2, true);
        assert!(note(&s2).is_none());
        // A dead hook shows in the heartbeat (review S1).
        assert_eq!(hb["f10_enabled"], false);
        s2.set_f10_listening(true);
        let hb = combat_beat(&mut s2, &dir2, &w2, true);
        assert_eq!(hb["f10_enabled"], true);
        // Not in the combat view, or with the old automatic start: no note.
        s2.popup_view = true;
        combat_beat(&mut s2, &dir2, &w2, true);
        assert!(note(&s2).is_none());
        s2.popup_view = false;
        s2.auto_first_click = true;
        combat_beat(&mut s2, &dir2, &w2, true);
        assert!(note(&s2).is_none());
        cleanup(&dir, &w);
        cleanup(&dir2, &w2);
    }

    fn last_heartbeat(dir: &Path) -> serde_json::Value {
        let log = std::fs::read_to_string(dir.join("advice.jsonl")).unwrap();
        log.lines()
            .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
            .rfind(|v| v["kind"] == "heartbeat")
            .expect("a heartbeat line")
    }

    #[test]
    fn a_live_f10_grant_is_voided_by_stop_chord_stop_file_or_change() {
        let (mut s, dir, w, stop) = f10_session("f10h", false);
        f10_warm(&mut s, &dir, &w, 4);
        s.f10_press(&dd_ui::control::StartPress::for_test(Instant::now()));
        assert_eq!(f10_beat(&mut s, &dir, &w)["popup_dismiss_ok"], true);
        // The STOP file appears: the grant and the popup gate close.
        std::fs::write(&stop, b"").unwrap();
        let hb = f10_beat(&mut s, &dir, &w);
        assert!(hb["f10_grant_kind"].is_null() && hb["popup_dismiss_ok"] == false);
        std::fs::remove_file(&stop).unwrap();
        // No revival without a new press, which needs a fresh stable run.
        assert_eq!(f10_beat(&mut s, &dir, &w)["popup_dismiss_ok"], false);
        f10_warm(&mut s, &dir, &w, 5);
        s.f10_press(&dd_ui::control::StartPress::for_test(Instant::now()));
        assert_eq!(f10_beat(&mut s, &dir, &w)["popup_dismiss_ok"], true);
        // A stop chord closes F10 for the rest of the run.
        s.f10_cancel();
        let hb = f10_beat(&mut s, &dir, &w);
        assert!(hb["f10_grant_kind"].is_null() && hb["popup_dismiss_ok"] == false);
        s.f10_press(&dd_ui::control::StartPress::for_test(Instant::now()));
        let hb = f10_beat(&mut s, &dir, &w);
        assert!(hb["f10_grant_kind"].is_null());
        assert!(
            hb["f10_last_refusal"]
                .to_string()
                .contains("cancelled_by_stop_chord")
        );
        cleanup(&dir, &w);
    }

    #[test]
    fn without_a_listener_or_press_nothing_starts_and_the_default_needs_f10() {
        // --no-f10 style: no listener, nobody calls f10_press.
        let (mut s, dir, w, _stop) = f10_session("f10i", false);
        s.set_f10_listening(false);
        let hb = f10_warm(&mut s, &dir, &w, 12);
        assert_eq!(hb["f10_enabled"], false);
        assert_eq!(hb["popup_dismiss_ok"], false);
        assert_eq!(hb["first_click_needs_f10"], true);
        assert!(!s.auto_first_click);
        cleanup(&dir, &w);
    }

    #[test]
    fn the_first_combat_click_needs_f10_on_top_of_every_d064_gate() {
        // Default: the F10 blocker is added, nothing is removed.
        assert_eq!(
            first_click_blockers_with_f10(vec![], true, false),
            vec!["f10_not_pressed"]
        );
        assert_eq!(
            first_click_blockers_with_f10(vec!["raid_age"], true, false),
            vec!["raid_age", "f10_not_pressed"]
        );
        // A grant satisfies only the F10 blocker: D-064 failures stay.
        assert!(first_click_blockers_with_f10(vec![], true, true).is_empty());
        assert_eq!(
            first_click_blockers_with_f10(vec!["party_mismatch"], true, true),
            vec!["party_mismatch"]
        );
        // --auto-first-click is the old behaviour, and still no relaxation.
        assert!(first_click_blockers_with_f10(vec![], false, false).is_empty());
        assert_eq!(
            first_click_blockers_with_f10(vec!["raid_age"], false, true),
            vec!["raid_age"]
        );
    }

    #[test]
    fn the_flags_parse_and_default_to_f10_required() {
        let base = ["--save-dir", "X:/s/profile_1"].map(String::from);
        let a = parse(base.iter().cloned()).unwrap();
        assert!(!a.no_f10 && !a.auto_first_click);
        let a = parse(
            base.iter()
                .cloned()
                .chain(["--no-f10", "--auto-first-click"].map(String::from)),
        )
        .unwrap();
        assert!(a.no_f10 && a.auto_first_click);
    }

    #[test]
    fn the_flag_off_keeps_todays_closed_gate() {
        let (mut s, dir, w) = first_start_session("fsb", false, false, true);
        for k in 1..=25u32 {
            let hb = fs_beat(&mut s, &dir, &w, popup_read());
            assert_eq!(hb["popup_dismiss_ok"], false, "heartbeat {k}");
            assert!(hb["popup_anchor_kind"].is_null() && hb["popup_anchor_ms"].is_null());
            assert_eq!(hb["popup_first_start_enabled"], false);
            assert_eq!(
                hb["popup_first_start_blockers"],
                serde_json::json!(["flag_off"])
            );
            let blockers = hb["popup_blockers"].to_string();
            assert!(blockers.contains("no_anchor_chain"), "{blockers}");
        }
        cleanup(&dir, &w);
    }

    #[test]
    fn the_flag_alone_does_nothing_while_the_compiled_in_latch_is_off() {
        // F4: the shipped latch is false, so --popup-first-start is inert
        // even with every other condition true.
        assert!(!std::hint::black_box(
            dd_app::popup::POPUP_FIRST_START_LATCH
        ));
        let (mut s, dir, w) = first_start_session("fsg", true, false, false);
        assert!(s.popup_first_start && !s.first_start_latch);
        for k in 1..=25u32 {
            let hb = fs_beat(&mut s, &dir, &w, popup_read());
            assert_eq!(hb["popup_dismiss_ok"], false, "heartbeat {k}");
            assert!(hb["popup_anchor_kind"].is_null());
            assert_eq!(hb["popup_first_start_enabled"], false);
            assert_eq!(
                hb["popup_first_start_blockers"],
                serde_json::json!(["flag_off"])
            );
            assert!(hb["popup_first_start_quiet_since_ms"].is_null());
        }
        cleanup(&dir, &w);
    }

    #[test]
    fn another_slot_written_since_the_game_started_keeps_the_gate_closed() {
        // The advisor started AFTER that write, so today's "quiet since the
        // advisor started" check passes; only the game-start bound refuses.
        let (mut s, dir, w) = first_start_session("fsc", true, true, true);
        for _ in 0..20 {
            let hb = fs_beat(&mut s, &dir, &w, popup_read());
            assert_eq!(hb["popup_dismiss_ok"], false);
            assert!(hb["popup_anchor_kind"].is_null());
            assert!(
                hb["popup_first_start_blockers"]
                    .to_string()
                    .contains("other_slots_not_quiet_since_game_start"),
                "{hb}"
            );
            assert!(hb["popup_first_start_quiet_since_ms"].is_null());
            assert!(
                !hb["popup_blockers"]
                    .to_string()
                    .contains("other_slots_not_quiet"),
                "the advisor-start check passes here: {hb}"
            );
        }
        cleanup(&dir, &w);
    }

    #[test]
    fn a_changing_popup_never_reaches_the_anchor() {
        let (mut s, dir, w) = first_start_session("fsd", true, false, true);
        for k in 0..40u32 {
            let mut r = popup_read();
            // The button flips every 10th heartbeat: never 15 in a row.
            if (k / 10) % 2 == 1 {
                r.popup_button = Some(screen::PopupButton::BottomCentre);
            }
            let hb = fs_beat(&mut s, &dir, &w, r);
            assert_eq!(hb["popup_dismiss_ok"], false, "heartbeat {k}");
            assert!(hb["popup_anchor_kind"].is_null());
        }
        cleanup(&dir, &w);
    }

    #[test]
    fn the_anchor_serves_one_popup_episode_per_advisor_run() {
        let (mut s, dir, w) = first_start_session("fse", true, false, true);
        let mut hb = serde_json::Value::Null;
        for _ in 0..15 {
            hb = fs_beat(&mut s, &dir, &w, popup_read());
        }
        assert_eq!(hb["popup_anchor_kind"], "process_save");
        // The popup is gone (closed by the click or by hand).
        let mut gone = popup_read();
        gone.context = screen::Context::Unknown;
        gone.popup_button = None;
        let hb = fs_beat(&mut s, &dir, &w, gone);
        assert!(hb["popup_anchor_kind"].is_null(), "{hb}");
        // A second popup, however long it stays, is not anchored again.
        for k in 0..30u32 {
            let hb = fs_beat(&mut s, &dir, &w, popup_read());
            assert_eq!(hb["popup_dismiss_ok"], false, "heartbeat {k}");
            assert!(hb["popup_anchor_kind"].is_null(), "heartbeat {k}");
            assert!(
                hb["popup_first_start_blockers"]
                    .to_string()
                    .contains("run_spent"),
                "{hb}"
            );
        }
        cleanup(&dir, &w);
    }

    #[test]
    fn a_lost_process_identity_breaks_the_anchor() {
        let (mut s, dir, w) = first_start_session("fsf", true, false, true);
        for _ in 0..15 {
            fs_beat(&mut s, &dir, &w, popup_read());
        }
        // The identity read is older than 3 s: not trusted, anchor spent.
        s.game_identity = s
            .game_identity
            .map(|(i, _)| (i, Instant::now() - Duration::from_secs(10)));
        s.on_screen(popup_read(), Instant::now(), Vec::new());
        s.last_heartbeat = None;
        s.heartbeat();
        let log = std::fs::read_to_string(dir.join("advice.jsonl")).unwrap();
        let hb: serde_json::Value = log
            .lines()
            .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
            .rfind(|v| v["kind"] == "heartbeat")
            .unwrap();
        assert_eq!(hb["popup_dismiss_ok"], false, "{hb}");
        assert!(hb["popup_anchor_kind"].is_null());
        cleanup(&dir, &w);
    }
}
