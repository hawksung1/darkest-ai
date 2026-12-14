//! The Windows layer: the Win32 mouse-injection backend and the window
//! facts. Type-checked on Linux with the `win32-typecheck` feature;
//! behaviour is unverified until `M-ACT-0` runs on the user's PC.
//!
//! The only way to get the backend is [`install`]: it builds the backend
//! and hands it straight to the safety root, which lets events out only
//! through a permitted `Execution` (the backend's `send` takes a token
//! nothing else can make). The backend type is private and has no public
//! constructor, so no crate can inject input past the gate.

mod host;
mod input;

use std::sync::Arc;

use dd_ui::control::{AlreadyInstalled, GateConfig, SafetyRoot};

pub use host::WinHost;

/// Installs the process's one [`SafetyRoot`] with the Win32 mouse backend
/// behind it. A second call in the same process fails. Called once, by the
/// advisor's entry point (`dd-app/src/main.rs`); a CI guard keeps every
/// other mention of this function out of the tree.
pub fn install(config: GateConfig) -> Result<SafetyRoot, AlreadyInstalled> {
    SafetyRoot::install_with_backend(config, Arc::new(input::SendInputBackend::new()))
}
