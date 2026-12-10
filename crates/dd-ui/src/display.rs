//! Platform-neutral display-setup math: screen rects in virtual-desktop
//! physical pixels (may be negative on multi-monitor setups), display-mode
//! guess and aspect class. The Win32 layer fills these from the OS.

/// A rectangle in virtual-desktop physical pixels (`right`/`bottom`
/// exclusive, like Win32 `RECT`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ScreenRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl ScreenRect {
    pub const fn new(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        ScreenRect {
            left,
            top,
            right,
            bottom,
        }
    }

    /// Width (saturating, so extreme OS values cannot overflow).
    pub fn width(&self) -> i32 {
        self.right.saturating_sub(self.left)
    }

    /// Height (saturating).
    pub fn height(&self) -> i32 {
        self.bottom.saturating_sub(self.top)
    }

    pub fn is_empty(&self) -> bool {
        self.width() <= 0 || self.height() <= 0
    }

    /// Area of the overlap with `o`.
    pub fn overlap_area(&self, o: &ScreenRect) -> i64 {
        let w = (self.right.min(o.right) - self.left.max(o.left)).max(0);
        let h = (self.bottom.min(o.bottom) - self.top.max(o.top)).max(0);
        i64::from(w) * i64::from(h)
    }
}

/// Display mode as far as window geometry can tell. Exclusive fullscreen
/// cannot be told apart from borderless fullscreen by rects alone
/// (experiment E5b); both are `FullscreenLike`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisplayMode {
    Windowed,
    /// No caption, client covers the monitor.
    FullscreenLike,
    /// No caption but smaller than the monitor (borderless window).
    BorderlessWindow,
    Unknown,
}

/// Guesses the mode from the game's client rect (screen coordinates), the
/// monitor rect and whether the window has a caption.
pub fn classify(client: ScreenRect, monitor: ScreenRect, has_caption: bool) -> DisplayMode {
    if client.is_empty() || monitor.is_empty() {
        return DisplayMode::Unknown;
    }
    if has_caption {
        return DisplayMode::Windowed;
    }
    if client == monitor {
        DisplayMode::FullscreenLike
    } else {
        DisplayMode::BorderlessWindow
    }
}

/// Aspect-ratio class used to pick an anchor set (design 11.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AspectClass {
    R4x3,
    R16x10,
    R16x9,
    R21x9,
    Other,
}

pub fn aspect_class(w: i32, h: i32) -> AspectClass {
    if w <= 0 || h <= 0 {
        return AspectClass::Other;
    }
    let r = w as f32 / h as f32;
    let near = |t: f32| (r - t).abs() / t < 0.03;
    if near(4.0 / 3.0) {
        AspectClass::R4x3
    } else if near(16.0 / 10.0) {
        AspectClass::R16x10
    } else if near(16.0 / 9.0) {
        AspectClass::R16x9
    } else if (2.3..=2.5).contains(&r) {
        // 2560x1080 (2.37), 3440x1440 (2.39), 3840x1600 (2.4).
        AspectClass::R21x9
    } else {
        AspectClass::Other
    }
}

/// Where the overlay window goes: exactly over the game's client area
/// (physical pixels). `None` when the game is minimized or has no area.
pub fn overlay_rect(client: ScreenRect) -> Option<ScreenRect> {
    (!client.is_empty()).then_some(client)
}

/// The monitor (index into `monitors`) showing most of `r`.
pub fn best_monitor(r: ScreenRect, monitors: &[ScreenRect]) -> Option<usize> {
    monitors
        .iter()
        .enumerate()
        .map(|(i, m)| (i, m.overlap_area(&r)))
        .filter(|&(_, a)| a > 0)
        .max_by_key(|&(i, a)| (a, std::cmp::Reverse(i)))
        .map(|(i, _)| i)
}

/// What the overlay knows about the followed game window in one poll.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowState {
    pub minimized: bool,
    /// `IsWindowVisible`.
    pub visible: bool,
    /// DWM-cloaked (e.g. on another virtual desktop).
    pub cloaked: bool,
    /// The foreground window belongs to the game's process.
    pub foreground_is_game: bool,
}

/// Why the overlay is hidden.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HideReason {
    Gone,
    Minimized,
    Invisible,
    Cloaked,
    /// Another application is in front (review M-6): the topmost HUD would
    /// otherwise cover the browser or editor the user switched to.
    NotForeground,
}

/// Show or hide the overlay for the followed window `w` (`None` = gone).
/// With `hide_in_background`, the overlay shows only while the game is in
/// the foreground.
pub fn overlay_visibility(
    w: Option<WindowState>,
    hide_in_background: bool,
) -> Result<(), HideReason> {
    let w = w.ok_or(HideReason::Gone)?;
    if w.minimized {
        Err(HideReason::Minimized)
    } else if !w.visible {
        Err(HideReason::Invisible)
    } else if w.cloaked {
        Err(HideReason::Cloaked)
    } else if hide_in_background && !w.foreground_is_game {
        Err(HideReason::NotForeground)
    } else {
        Ok(())
    }
}

/// `WDA_EXCLUDEFROMCAPTURE` exists from Windows 10 2004 (build 19041). On
/// older builds `SetWindowDisplayAffinity` silently treats it as
/// `WDA_MONITOR`, which blacks out the whole overlay area in every capture
/// (review M-5), so it must not be requested there.
pub const CAPTURE_EXCLUSION_MIN_BUILD: u32 = 19041;

pub fn capture_exclusion_supported(os_build: Option<u32>) -> bool {
    os_build.is_some_and(|b| b >= CAPTURE_EXCLUSION_MIN_BUILD)
}

/// Lower bound of the HUD scale for a monitor DPI (96 = 100 %), so text
/// stays readable in small windows on high-DPI monitors. A missing or
/// absurd DPI falls back to 100 %.
pub fn min_scale_for_dpi(dpi: u32) -> f32 {
    let dpi = if (48..=960).contains(&dpi) { dpi } else { 96 };
    0.85 * dpi as f32 / 96.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_modes() {
        let mon = ScreenRect::new(0, 0, 2560, 1080);
        assert_eq!(
            classify(ScreenRect::new(100, 100, 1380, 820), mon, true),
            DisplayMode::Windowed
        );
        assert_eq!(classify(mon, mon, false), DisplayMode::FullscreenLike);
        assert_eq!(
            classify(ScreenRect::new(0, 0, 1920, 1080), mon, false),
            DisplayMode::BorderlessWindow
        );
        assert_eq!(
            classify(ScreenRect::default(), mon, false),
            DisplayMode::Unknown
        );
    }

    /// Review M-6: hidden whenever the game is not what the user sees.
    #[test]
    fn overlay_hides_unless_the_game_is_in_front() {
        let front = WindowState {
            minimized: false,
            visible: true,
            cloaked: false,
            foreground_is_game: true,
        };
        assert_eq!(overlay_visibility(Some(front), true), Ok(()));
        let back = WindowState {
            foreground_is_game: false,
            ..front
        };
        assert_eq!(
            overlay_visibility(Some(back), true),
            Err(HideReason::NotForeground)
        );
        assert_eq!(overlay_visibility(Some(back), false), Ok(()));
        assert_eq!(overlay_visibility(None, false), Err(HideReason::Gone));
        for (w, r) in [
            (
                WindowState {
                    minimized: true,
                    ..front
                },
                HideReason::Minimized,
            ),
            (
                WindowState {
                    visible: false,
                    ..front
                },
                HideReason::Invisible,
            ),
            (
                WindowState {
                    cloaked: true,
                    ..front
                },
                HideReason::Cloaked,
            ),
        ] {
            assert_eq!(overlay_visibility(Some(w), false), Err(r));
        }
    }

    /// Review M-5: never request capture exclusion before build 19041.
    #[test]
    fn capture_exclusion_needs_windows_10_2004() {
        assert!(!capture_exclusion_supported(None));
        assert!(!capture_exclusion_supported(Some(18363)));
        assert!(capture_exclusion_supported(Some(19041)));
        assert!(capture_exclusion_supported(Some(26100)));
    }

    #[test]
    fn min_scale_follows_monitor_dpi() {
        assert!((min_scale_for_dpi(96) - 0.85).abs() < 1e-6);
        assert!((min_scale_for_dpi(144) - 1.275).abs() < 1e-6);
        assert!((min_scale_for_dpi(0) - 0.85).abs() < 1e-6);
        assert!((min_scale_for_dpi(100_000) - 0.85).abs() < 1e-6);
        let r = ScreenRect::new(i32::MIN, 0, i32::MAX, 10);
        assert_eq!(r.width(), i32::MAX);
    }

    #[test]
    fn aspect_classes() {
        assert_eq!(aspect_class(1280, 720), AspectClass::R16x9);
        assert_eq!(aspect_class(3840, 2160), AspectClass::R16x9);
        assert_eq!(aspect_class(2560, 1080), AspectClass::R21x9);
        assert_eq!(aspect_class(3440, 1440), AspectClass::R21x9);
        assert_eq!(aspect_class(1920, 1200), AspectClass::R16x10);
        assert_eq!(aspect_class(1024, 768), AspectClass::R4x3);
        assert_eq!(aspect_class(1000, 1000), AspectClass::Other);
    }

    #[test]
    fn multi_monitor_with_negative_coordinates() {
        let left = ScreenRect::new(-1920, 0, 0, 1080);
        let main = ScreenRect::new(0, 0, 2560, 1080);
        let game = ScreenRect::new(-1700, 100, -420, 820);
        assert_eq!(best_monitor(game, &[main, left]), Some(1));
        let straddle = ScreenRect::new(-300, 0, 1000, 720);
        assert_eq!(best_monitor(straddle, &[main, left]), Some(0));
        assert_eq!(overlay_rect(game), Some(game));
        assert_eq!(overlay_rect(ScreenRect::new(0, 0, 0, 0)), None);
        assert_eq!(
            best_monitor(ScreenRect::new(5000, 0, 5100, 10), &[main]),
            None
        );
    }
}
