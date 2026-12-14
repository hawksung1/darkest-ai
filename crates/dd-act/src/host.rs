//! The facts the Actuator needs from outside, as small traits. The live
//! implementations are in `win` (Windows) and in the wiring code (screen
//! reader, HUD renderer, F10-start); tests use fakes. Every trait is
//! "report what is true now": the Actuator caches nothing and treats a
//! missing answer as a refusal.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use dd_core::{ActionKind, Screen, StateVersion};

use crate::geometry::{ClientGeometry, ScreenRect};
use crate::target::SubScreen;

/// The game window, read from the OS now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowFacts {
    /// Owner process of the foreground window.
    pub pid: u32,
    /// Process creation time (or any value that changes when the pid is
    /// reused): the session binds to `(pid, start_key)`.
    pub start_key: u64,
    /// The process image is the game's (name and folder).
    pub image_ok: bool,
    /// The window is the foreground window.
    pub foreground: bool,
    pub minimized: bool,
    /// The tool is per-monitor-DPI-aware (client pixels are physical).
    pub per_monitor_aware: bool,
    pub geometry: ClientGeometry,
    pub virtual_screen: ScreenRect,
}

/// OS facts. Production: `win::WinHost`.
pub trait Host: Send + Sync {
    /// The foreground window's facts, or why they cannot be read.
    fn window(&self) -> Result<WindowFacts, String>;
    /// Time since the last input of any kind (ours included), `None` when
    /// it cannot be read.
    fn user_idle(&self) -> Option<Duration>;
    /// The process owning the top-level window under screen point `(x, y)`.
    fn pid_at(&self, x: i32, y: i32) -> Option<u32>;
    /// Where the cursor is now (screen pixels), `None` when unreadable.
    fn cursor_pos(&self) -> Option<(i32, i32)>;
}

/// The user's mouse as a listen-only low-level hook sees it (P-5): how long
/// ago the user last moved or clicked the mouse. Input injected by any
/// program, ours included, never counts (the hook ignores injected events),
/// so our own clicks do not look like a hand on the mouse. `None` = the hook
/// is not running or its answer is not trustworthy: the Actuator refuses.
pub trait UserMouse: Send + Sync {
    fn idle(&self) -> Option<Duration>;
}

impl UserMouse for dd_ui::control::UserMouseWatch {
    fn idle(&self) -> Option<Duration> {
        dd_ui::control::UserMouseWatch::idle(self)
    }
}

/// No mouse hook: never answers (the Actuator then never clicks).
#[derive(Debug, Clone, Copy, Default)]
pub struct NoMouseHook;

impl UserMouse for NoMouseHook {
    fn idle(&self) -> Option<Duration> {
        None
    }
}

/// The user's hardware presses of the consent keys (the confirm key of the
/// gate and the F10 start key): when the latest one happened, as the OS saw
/// it. A consent key press is the user's own input; the idle rule would
/// otherwise read it as "the user is at the PC" and refuse the very click it
/// consents to (review A3 of `docs/reviews/2026-12-14-dd-act-security.md`).
/// The Actuator lets ONE press cover ONE click, only while the press is the
/// last input on the PC; the implementor feeds only presses that came out
/// of the hardware-only filters of `dd_ui::control` (injected keys never
/// produce one).
pub trait HardPress: Send + Sync {
    fn latest(&self) -> Option<Instant>;
}

/// No press is ever reported: the idle rule stays as strict as before.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoPress;

impl HardPress for NoPress {
    fn latest(&self) -> Option<Instant> {
        None
    }
}

/// What the screen reader recognized.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScreenRead {
    pub screen: Screen,
    pub sub: Option<SubScreen>,
    /// When the frame was read.
    pub at: Instant,
}

/// The screen reader. `None` = nothing recognized.
pub trait ScreenProbe: Send + Sync {
    fn current(&self) -> Option<ScreenRead>;
}

/// Proof that a badge was drawn (D-068/D-070): reported by the renderer
/// after each presented frame, per badge in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BadgeProof {
    /// Badge key of the target ([`crate::TargetId::badge_key`]).
    pub key: String,
    /// The observation the badge was computed for.
    pub version: StateVersion,
    /// The whole percent drawn on the badge.
    pub pct: u8,
    /// When this badge (same key, version and number) first appeared.
    pub shown_since: Instant,
    /// The latest presented frame that contained it.
    pub presented_at: Instant,
}

/// The HUD's report of presented badges.
pub trait BadgeSource: Send + Sync {
    /// The badge currently drawn for `key`, if any.
    fn badge(&self, key: &str) -> Option<BadgeProof>;
}

/// The F10-start consent (D-081). Implemented by the F10 start handler of
/// `feature/f10-start`; this crate only asks. Default for any build that
/// does not wire it is [`NoConsent`].
///
/// The consent is **single use**: it is spent by the click it covers (the
/// grant of the first-contact click of one press: bound to a click kind,
/// the badge of the target and the observation, and expiring on its own
/// TTL). A second click needs a second grant.
pub trait StartConsent: Send + Sync {
    /// Spends the grant for a click of `kind` on the target whose badge key
    /// is `badge_key`, in observation `version`. `false` = no valid grant
    /// (none, spent, expired, for another kind or target, or revoked by a
    /// stop, a slot change or a restart); the click must not be sent.
    fn consume(&self, kind: ActionKind, badge_key: &str, version: StateVersion) -> bool;
}

/// Never granted.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoConsent;

impl StartConsent for NoConsent {
    fn consume(&self, _kind: ActionKind, _badge_key: &str, _version: StateVersion) -> bool {
        false
    }
}

/// The emergency stop as this crate sees it. `dd_ui::EmergencyStop`
/// implements it; tests use a flag.
pub trait StopSignal: Send + Sync {
    fn is_stopped(&self) -> bool;
    /// Latches the stop.
    fn trigger(&self);
}

impl StopSignal for dd_ui::EmergencyStop {
    fn is_stopped(&self) -> bool {
        dd_ui::EmergencyStop::is_stopped(self)
    }

    fn trigger(&self) {
        dd_ui::EmergencyStop::trigger(self);
    }
}

/// The STOP file (`%USERPROFILE%\dd-watch\STOP`, the same file the PC
/// helpers honor). Present = stop. A path that cannot be examined counts as
/// present (fail closed).
#[derive(Debug, Clone)]
pub struct StopFile {
    path: PathBuf,
}

impl StopFile {
    pub fn new(path: PathBuf) -> Self {
        StopFile { path }
    }

    /// `%USERPROFILE%\dd-watch\STOP`; `None` when the profile folder is
    /// unknown (then no Actuator can be built).
    pub fn default_path() -> Option<StopFile> {
        let home = std::env::var_os("USERPROFILE")?;
        let mut p = PathBuf::from(home);
        p.push("dd-watch");
        p.push("STOP");
        Some(StopFile::new(p))
    }

    pub fn present(&self) -> bool {
        match std::fs::symlink_metadata(&self.path) {
            Ok(_) => true,
            Err(e) => e.kind() != std::io::ErrorKind::NotFound,
        }
    }

    pub fn path(&self) -> &std::path::Path {
        &self.path
    }
}

/// Whether `path` is the game's process image: the file name is one of
/// `dd_ui::control::GAME_PROCESS_NAMES` and it sits in
/// `...\_windows\win64\` (the Steam layout `steamapps\common\DarkestDungeon\
/// _windows\win64\Darkest.exe`; the folder rule is [unverified] until
/// `M-ACT-0` records the real path). Case-insensitive, either separator.
pub fn image_matches(path: &str) -> bool {
    let parts: Vec<String> = path
        .split(['\\', '/'])
        .filter(|p| !p.is_empty())
        .map(str::to_ascii_lowercase)
        .collect();
    let n = parts.len();
    n >= 3
        && dd_ui::control::GAME_PROCESS_NAMES
            .iter()
            .any(|g| *g == parts[n - 1])
        && parts[n - 2] == "win64"
        && parts[n - 3] == "_windows"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_consent_is_never_granted() {
        let clock = dd_core::StateClock::new();
        let v = clock.observe();
        for kind in [ActionKind::Pass, ActionKind::Skill, ActionKind::Embark] {
            assert!(!NoConsent.consume(kind, "ui.pass", v));
        }
    }

    #[test]
    fn only_the_games_image_in_its_folder_matches() {
        for ok in [
            r"C:\Program Files (x86)\Steam\steamapps\common\DarkestDungeon\_windows\win64\Darkest.exe",
            r"d:\lib\steamapps\common\darkestdungeon\_WINDOWS\WIN64\DARKEST.EXE",
            "/x/_windows/win64/darkest.exe",
        ] {
            assert!(image_matches(ok), "{ok}");
        }
        for bad in [
            r"C:\tmp\Darkest.exe",
            r"C:\x\_windows\win64\notepad.exe",
            r"C:\x\_windows\win32\Darkest.exe",
            r"C:\x\win64\Darkest.exe",
            r"C:\x\_windows\win64\Darkest.exe.bak",
            "",
            "Darkest.exe",
        ] {
            assert!(!image_matches(bad), "{bad}");
        }
    }
}
