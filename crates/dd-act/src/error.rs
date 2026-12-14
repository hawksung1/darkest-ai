//! Why the Actuator did not click. Every variant is a refusal: nothing was
//! sent (or, for [`Refusal::Gate`] and [`Refusal::SendFailed`], the gate has
//! latched the stop and released everything).

use std::fmt;

use dd_ui::control::GateError;

/// A reason for sending no input. Matched in tests, shown in logs.
#[derive(Debug, Clone, PartialEq)]
pub enum Refusal {
    /// The target is not in any registry (or the index is out of range, or
    /// it is a region rather than a button).
    UnknownTarget,
    /// The target's coordinate has not been measured / verified (the badge
    /// key names it).
    TargetUnverified(String),
    /// The plan has no click: unsupported kind or screen, an unread lookup,
    /// an unexpected parameter. Nothing is clicked.
    EmptyPlan,
    /// The plan breaks a safety invariant (reason).
    InvalidPlan(&'static str),
    /// The emergency stop is latched.
    Stopped,
    /// The STOP file exists (the stop was latched by this check).
    StopFile,
    /// The F10-start consent is not granted.
    NoConsent,
    /// No spare test slot is bound.
    NoSlot,
    /// The bound slot is `profile_0`, the user's real campaign.
    ProfileZero,
    /// The action was computed for an older observation.
    StaleObservation,
    /// The plan context was not read from the observation of the action.
    ContextMismatch,
    /// The observation version comes from another clock.
    ForeignObservation,
    /// The screen reader has nothing (or nothing fresh).
    ScreenUnread,
    /// The recognized screen is not the one the click needs.
    WrongScreen,
    /// The sub-screen is unknown or not the one the click needs.
    WrongSubScreen,
    /// The window facts could not be read (reason).
    WindowUnavailable(String),
    /// The game window is not in the foreground (or is minimized).
    NotForeground,
    /// The foreground window is not the game's process image.
    WrongProcess,
    /// The game process is not the one the session is bound to.
    ProcessChanged,
    /// The tool is not per-monitor-DPI-aware, so client pixels are not
    /// physical pixels.
    DpiUnaware,
    /// The client area is not a measured size.
    LayoutSizeUnverified { w: u32, h: u32 },
    /// The mapped point is outside the client area or the virtual screen,
    /// or the window under it is not the game's.
    PointOutside,
    /// The cursor is not where the move put it (a hand on the mouse).
    CursorMoved,
    /// The user used the PC (input that is not ours).
    UserActive,
    /// No badge for this click has been presented.
    NoBadge,
    /// The badge belongs to another observation, or is not current.
    BadgeStale,
    /// The badge number differs from the advice number of the click.
    BadgeNumberMismatch,
    /// The badge has not been on screen long enough.
    BadgeDwell,
    /// The click has no logged advice number.
    NoAdviceNumber,
    /// Too soon after the last click, or too many clicks this minute.
    RateLimited,
    /// Another click is in flight.
    InFlight,
    /// The gate refused or aborted (description).
    Gate(GateError),
    /// The input backend failed (description).
    SendFailed(String),
    /// Too many anomalies in a row; the stop was latched.
    TooManyAnomalies,
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refusal::TargetUnverified(k) => write!(f, "target {k} is not verified"),
            Refusal::InvalidPlan(why) => write!(f, "invalid plan: {why}"),
            Refusal::WindowUnavailable(why) => write!(f, "game window unavailable: {why}"),
            Refusal::LayoutSizeUnverified { w, h } => {
                write!(f, "client size {w}x{h} is not a measured layout size")
            }
            Refusal::Gate(why) => write!(f, "gate: {why:?}"),
            Refusal::SendFailed(why) => write!(f, "input backend: {why}"),
            other => write!(f, "{}", name_of(other)),
        }
    }
}

fn name_of(r: &Refusal) -> &'static str {
    match r {
        Refusal::UnknownTarget => "unknown target",
        Refusal::EmptyPlan => "no click for this action",
        Refusal::Stopped => "emergency stop latched",
        Refusal::StopFile => "STOP file present",
        Refusal::NoConsent => "start consent not granted",
        Refusal::NoSlot => "no spare slot bound",
        Refusal::ProfileZero => "profile_0 is never played",
        Refusal::StaleObservation => "stale observation",
        Refusal::ContextMismatch => "screen context is not from this observation",
        Refusal::ForeignObservation => "foreign observation",
        Refusal::ScreenUnread => "screen not read (or stale)",
        Refusal::WrongScreen => "wrong screen",
        Refusal::WrongSubScreen => "wrong or unknown sub-screen",
        Refusal::NotForeground => "game not in the foreground",
        Refusal::WrongProcess => "foreground window is not the game",
        Refusal::ProcessChanged => "game process changed",
        Refusal::DpiUnaware => "tool is not per-monitor DPI aware",
        Refusal::PointOutside => "click point outside the game window",
        Refusal::CursorMoved => "cursor is not at the click point",
        Refusal::UserActive => "user is using the PC",
        Refusal::NoBadge => "badge not shown",
        Refusal::BadgeStale => "badge is not current",
        Refusal::BadgeNumberMismatch => "badge number differs from the advice",
        Refusal::BadgeDwell => "badge dwell not elapsed",
        Refusal::NoAdviceNumber => "no logged advice number",
        Refusal::RateLimited => "rate limited",
        Refusal::InFlight => "another click is in flight",
        Refusal::TooManyAnomalies => "too many anomalies, stop latched",
        _ => "refused",
    }
}

impl std::error::Error for Refusal {}
