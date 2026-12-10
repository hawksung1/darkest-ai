//! Being a good background citizen: thread limit, lower priority, and a hook
//! that pauses training while the user is active (HANDOFF "Decisions": the
//! user must be able to keep using the PC).

use std::time::Duration;

/// Limits the global Rayon pool (simulator batches and burn `flex` kernels)
/// to `threads` workers. Call once, before any parallel work.
pub fn init_threads(threads: usize) -> Result<(), String> {
    rayon::ThreadPoolBuilder::new()
        .num_threads(threads.max(1))
        .thread_name(|i| format!("dd-train-{i}"))
        .build_global()
        .map_err(|e| e.to_string())
}

/// Lowers this process's CPU priority. Call before [`init_threads`]: on
/// Linux the nice value is per thread and new threads inherit it.
/// Linux/Unix: `setpriority(PRIO_PROCESS, 0, 10)`. Windows:
/// `SetPriorityClass(GetCurrentProcess(), BELOW_NORMAL_PRIORITY_CLASS)`
/// [unverified on Windows: type-checked only via CI].
pub fn lower_priority() -> Result<(), String> {
    #[cfg(unix)]
    {
        // SAFETY: plain syscall wrapper with no pointers; `who = 0` = caller.
        let rc = unsafe { libc::setpriority(libc::PRIO_PROCESS as _, 0, 10) };
        if rc != 0 {
            return Err(std::io::Error::last_os_error().to_string());
        }
        Ok(())
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Threading::{
            BELOW_NORMAL_PRIORITY_CLASS, GetCurrentProcess, SetPriorityClass,
        };
        // SAFETY: the pseudo-handle from GetCurrentProcess is always valid.
        let ok = unsafe { SetPriorityClass(GetCurrentProcess(), BELOW_NORMAL_PRIORITY_CLASS) };
        if ok == 0 {
            return Err(std::io::Error::last_os_error().to_string());
        }
        Ok(())
    }
    #[cfg(not(any(unix, windows)))]
    {
        Err("lowering priority is not supported on this platform".into())
    }
}

/// Tells the trainer whether the user is using the PC right now.
pub trait ActivityMonitor {
    /// True while training should stay paused.
    fn user_active(&self) -> bool;
}

/// Stub monitor: never active. The real one (Windows idle time via
/// `GetLastInputInfo`, training only, since dd-train injects no input) is
/// future work; until then `--pause-when-active` is accepted but inert.
#[derive(Debug, Clone, Copy, Default)]
pub struct NeverActive;

impl ActivityMonitor for NeverActive {
    fn user_active(&self) -> bool {
        false
    }
}

/// Blocks while `monitor` reports activity, polling every `poll`. Returns
/// the number of polls spent waiting.
pub fn wait_while_active<M: ActivityMonitor + ?Sized>(monitor: &M, poll: Duration) -> u64 {
    let mut n = 0;
    while monitor.user_active() {
        std::thread::sleep(poll);
        n += 1;
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    struct ActiveTwice(Cell<u32>);
    impl ActivityMonitor for ActiveTwice {
        fn user_active(&self) -> bool {
            let n = self.0.get();
            self.0.set(n + 1);
            n < 2
        }
    }

    #[test]
    fn waits_until_the_monitor_reports_idle() {
        assert_eq!(wait_while_active(&NeverActive, Duration::ZERO), 0);
        assert_eq!(
            wait_while_active(&ActiveTwice(Cell::new(0)), Duration::ZERO),
            2
        );
    }
}
