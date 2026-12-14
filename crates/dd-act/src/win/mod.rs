//! The Windows layer: the Win32 mouse-injection backend and the window facts.
//! Type-checked on Linux with the `win32-typecheck` feature; behaviour is
//! unverified until `M-ACT-0` runs on the user's PC.

mod host;
mod input;

pub use host::WinHost;
pub use input::SendInputBackend;
