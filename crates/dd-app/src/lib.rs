//! Library part of the shipped app: wiring between Brains and the HUD.
//! The binaries (`dd-advisor`, `dd-hud-demo`) are thin front ends.

pub mod advice;
pub mod bgprobe;
#[cfg(any(windows, feature = "win32-typecheck"))]
pub mod bgprobe_win;
pub mod clickflow;
pub mod hudbox;
pub mod live;
pub mod paths;
pub mod popup;
pub mod scoring;
pub mod screen;
pub mod screenrec;
pub mod slot_quiet;
pub mod start;
pub mod walk;
pub mod walk_plan;
