//! Win32 side of the safety layer (reviews B-3, B-4, M-7). **Sends no
//! input.** Type-checked on Linux with `win32-typecheck`; behaviour is
//! unverified until E6 on the user's PC.
//!
//! - [`game_in_front`]: live check that the foreground window belongs to
//!   DD1's process ([`GAME_PROCESS_NAMES`]), is not minimized, and that the
//!   game process is not elevated (UIPI would block input to it, and an
//!   elevated game is outside our rights). No cached HWND.
//! - [`current_process_elevated`]: `TokenElevation` of our own token.
//! - [`StopHotkeys`]: `RegisterHotKey` for every emergency-stop chord
//!   (D-039, `MOD_NOREPEAT`). Registration sets the "stop keys registered"
//!   fact; dropping it clears the fact. `RegisterHotKey` also fires for
//!   injected keys; for the stop that is the safe direction.
//! - [`KeyboardHook`]: `WH_KEYBOARD_LL` hook. Its procedure turns
//!   `KBDLLHOOKSTRUCT` into crate-internal raw events with the injected
//!   flags (`LLKHF_INJECTED`, `LLKHF_LOWER_IL_INJECTED`), `dwExtraInfo` and
//!   the OS event time (`time` is a `GetTickCount` value, mapped to
//!   `Instant` by its age). [`drain_gestures`] runs them through the
//!   [`GestureFilter`]. The hook service installs it only while DD1 is in
//!   front (the filter re-checks DD1's foreground state at every Confirm
//!   press anyway). LL hooks run on the installing thread's message loop,
//!   so that thread must pump messages; Windows silently removes a hook
//!   whose procedure is too slow (`LowLevelHooksTimeout`), so the
//!   procedure only queues the event.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::marker::PhantomData;
use std::sync::Arc;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::Security::{
    GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation,
};
use windows_sys::Win32::System::SystemInformation::GetTickCount;
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, RegisterHotKey,
    UnregisterHotKey,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetForegroundWindow, GetWindowThreadProcessId, HC_ACTION, HHOOK, IsIconic,
    KBDLLHOOKSTRUCT, LLKHF_INJECTED, LLKHF_LOWER_IL_INJECTED, SetWindowsHookExW,
    UnhookWindowsHookEx, WH_KEYBOARD_LL, WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP,
};

use crate::control::{
    EmergencyStop, Env, GAME_PROCESS_NAMES, GestureFilter, HotkeyService, RawKeyEvent,
    StartKeyEvent, StartKeyFilter, UserGesture,
};
use crate::hotkeys::{DEFAULT_HOTKEYS, HotkeyAction};

struct Handle(HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: a handle we opened and own.
            unsafe { CloseHandle(self.0) };
        }
    }
}

fn token_elevated(process: HANDLE) -> Option<bool> {
    let mut token: HANDLE = std::ptr::null_mut();
    // SAFETY: valid process handle and out pointer.
    if unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) } == 0 {
        return None;
    }
    let token = Handle(token);
    let mut elev = TOKEN_ELEVATION { TokenIsElevated: 0 };
    let mut len = 0u32;
    // SAFETY: the buffer is a TOKEN_ELEVATION of the given size.
    let ok = unsafe {
        GetTokenInformation(
            token.0,
            TokenElevation,
            (&mut elev as *mut TOKEN_ELEVATION).cast(),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut len,
        )
    };
    (ok != 0).then_some(elev.TokenIsElevated != 0)
}

/// Whether this process runs elevated (`None` when it cannot be read).
pub fn current_process_elevated() -> Option<bool> {
    // SAFETY: pseudo handle, never closed.
    token_elevated(unsafe { GetCurrentProcess() })
}

/// DD1 owns the foreground window, which is not minimized, and DD1 is not
/// elevated. Every call asks the OS again.
pub fn game_in_front() -> Result<(), &'static str> {
    // SAFETY: no arguments.
    let hwnd: HWND = unsafe { GetForegroundWindow() };
    if hwnd.is_null() {
        return Err("no foreground window");
    }
    // SAFETY: plain window query.
    if unsafe { IsIconic(hwnd) } != 0 {
        return Err("game minimized");
    }
    let mut pid = 0u32;
    // SAFETY: valid out pointer.
    unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
    if pid == 0 {
        return Err("no owner process");
    }
    // SAFETY: plain open with query-limited rights.
    let process = Handle(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) });
    if process.0.is_null() {
        return Err("cannot open the foreground process");
    }
    let mut buf = [0u16; 1024];
    let mut len = buf.len() as u32;
    // SAFETY: buffer and its length in characters.
    if unsafe {
        QueryFullProcessImageNameW(process.0, PROCESS_NAME_WIN32, buf.as_mut_ptr(), &mut len)
    } == 0
    {
        return Err("cannot read the foreground process name");
    }
    let path = String::from_utf16_lossy(&buf[..len as usize]);
    let file = path.rsplit(['\\', '/']).next().unwrap_or("");
    if !GAME_PROCESS_NAMES
        .iter()
        .any(|n| file.eq_ignore_ascii_case(n))
    {
        return Err("foreground window is not the game");
    }
    match token_elevated(process.0) {
        Some(false) => Ok(()),
        Some(true) => Err("game runs elevated"),
        None => Err("cannot read the game's elevation"),
    }
}

/// Every emergency-stop chord registered with `RegisterHotKey` on one
/// window. The owning thread calls [`StopHotkeys::on_hotkey`] for each
/// `WM_HOTKEY`.
#[derive(Debug)]
pub struct StopHotkeys {
    hwnd: HWND,
    ids: Vec<i32>,
    stop: EmergencyStop,
    hotkeys: Arc<Env>,
}

/// First hotkey id we use (ids are per window).
const STOP_ID_BASE: i32 = 0x5D00;

impl StopHotkeys {
    /// Registers every stop chord of [`DEFAULT_HOTKEYS`]. Fails (and
    /// registers nothing) if any chord is taken: then single step and
    /// auto-play stay disabled. Returns the virtual key that failed.
    ///
    /// # Safety
    /// `hwnd` must be a live window owned by the calling thread, whose
    /// message loop forwards `WM_HOTKEY` to [`StopHotkeys::on_hotkey`].
    pub unsafe fn register(
        hwnd: HWND,
        stop: &EmergencyStop,
        service: &HotkeyService,
    ) -> Result<StopHotkeys, u16> {
        let mut me = StopHotkeys {
            hwnd,
            ids: Vec::new(),
            stop: stop.clone(),
            hotkeys: service.env.clone(),
        };
        for (i, (_, c)) in DEFAULT_HOTKEYS
            .iter()
            .filter(|(a, _)| *a == HotkeyAction::EmergencyStop)
            .enumerate()
        {
            let mut mods: HOT_KEY_MODIFIERS = MOD_NOREPEAT;
            if c.ctrl {
                mods |= MOD_CONTROL;
            }
            if c.shift {
                mods |= MOD_SHIFT;
            }
            if c.alt {
                mods |= MOD_ALT;
            }
            let id = STOP_ID_BASE + i as i32;
            // SAFETY: plain registration on our window.
            if unsafe { RegisterHotKey(hwnd, id, mods, u32::from(c.vk)) } == 0 {
                return Err(c.vk); // `me` drops and unregisters the rest
            }
            me.ids.push(id);
        }
        me.hotkeys.set_stop_registered(true);
        Ok(me)
    }

    /// Handles a `WM_HOTKEY` id; `true` if it was a stop chord (the stop
    /// is then latched).
    pub fn on_hotkey(&self, id: i32) -> bool {
        let ours = self.ids.contains(&id);
        if ours {
            self.stop.trigger();
        }
        ours
    }
}

impl Drop for StopHotkeys {
    fn drop(&mut self) {
        self.hotkeys.set_stop_registered(false);
        for id in self.ids.drain(..) {
            // SAFETY: ids we registered on this window.
            unsafe { UnregisterHotKey(self.hwnd, id) };
        }
    }
}

thread_local! {
    static RAW: RefCell<VecDeque<RawKeyEvent>> = const { RefCell::new(VecDeque::new()) };
}

/// Bound on queued events (the hook thread drains them every loop).
const RAW_QUEUE_MAX: usize = 256;

unsafe extern "system" fn ll_keyboard(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 && lparam != 0 {
        // SAFETY: for WH_KEYBOARD_LL with HC_ACTION, lparam points to a
        // KBDLLHOOKSTRUCT valid for this call.
        let k = unsafe { &*(lparam as *const KBDLLHOOKSTRUCT) };
        let msg = wparam as u32;
        let down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
        let up = msg == WM_KEYUP || msg == WM_SYSKEYUP;
        if down || up {
            // SAFETY: no arguments.
            let age = unsafe { GetTickCount() }.wrapping_sub(k.time);
            let now = Instant::now();
            let at = now
                .checked_sub(Duration::from_millis(u64::from(age)))
                .unwrap_or(now);
            let ev = RawKeyEvent {
                vk: k.vkCode as u16,
                down,
                injected: k.flags & (LLKHF_INJECTED | LLKHF_LOWER_IL_INJECTED) != 0,
                extra_info: k.dwExtraInfo,
                at,
            };
            RAW.with(|q| {
                if let Ok(mut q) = q.try_borrow_mut()
                    && q.len() < RAW_QUEUE_MAX
                {
                    q.push_back(ev);
                }
            });
        }
    }
    // SAFETY: pass the event on unchanged; we never swallow keys.
    unsafe { CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam) }
}

/// The installed low-level keyboard hook (thread-bound: not `Send`).
/// Installing sets the "gesture hook installed" fact; dropping it
/// uninstalls the hook and clears the fact.
#[derive(Debug)]
pub struct KeyboardHook {
    hook: HHOOK,
    hotkeys: Arc<Env>,
    _thread_bound: PhantomData<*const ()>,
}

impl KeyboardHook {
    /// Installs the hook on the calling thread, which must pump messages.
    pub fn install(service: &HotkeyService) -> std::io::Result<KeyboardHook> {
        // SAFETY: a valid procedure; LL hooks need no module handle when
        // the procedure is in this process.
        let hook = unsafe {
            SetWindowsHookExW(WH_KEYBOARD_LL, Some(ll_keyboard), std::ptr::null_mut(), 0)
        };
        if hook.is_null() {
            return Err(std::io::Error::last_os_error());
        }
        let h = KeyboardHook {
            hook,
            hotkeys: service.env.clone(),
            _thread_bound: PhantomData,
        };
        h.hotkeys.set_gesture_hook(true);
        Ok(h)
    }
}

impl Drop for KeyboardHook {
    fn drop(&mut self) {
        self.hotkeys.set_gesture_hook(false);
        // SAFETY: the hook we installed.
        unsafe { UnhookWindowsHookEx(self.hook) };
        RAW.with(|q| q.borrow_mut().clear());
    }
}

/// Runs the events the hook queued on this thread through `filter`; the
/// gestures it accepted, oldest first. Stop chords latch the stop inside
/// the filter.
pub fn drain_gestures(filter: &mut GestureFilter) -> Vec<UserGesture> {
    let events: Vec<RawKeyEvent> = RAW.with(|q| q.borrow_mut().drain(..).collect());
    events
        .into_iter()
        .filter_map(|ev| filter.on_key(ev))
        .collect()
}

/// D-081 (F10 = start): a listen-only `WH_KEYBOARD_LL` hook that reports the
/// user's hardware F10 press (and any stop chord) through a
/// [`StartKeyFilter`]. It needs no [`HotkeyService`]/`SafetyRoot` (dd-advisor
/// has none): it is the same low-level hook and procedure as
/// [`KeyboardHook`], and it must not be installed together with it on one
/// thread (they share the thread's raw-event queue). It never swallows a
/// key and sends no input. Thread-bound: install and [`StartKeyHook::poll`]
/// on the thread that pumps messages (the overlay loop's).
#[derive(Debug)]
pub struct StartKeyHook {
    hook: HHOOK,
    filter: StartKeyFilter,
    _thread_bound: PhantomData<*const ()>,
}

impl StartKeyHook {
    /// Installs the hook on the calling thread, which must pump messages.
    pub fn install() -> std::io::Result<StartKeyHook> {
        // SAFETY: a valid procedure; LL hooks need no module handle when
        // the procedure is in this process.
        let hook = unsafe {
            SetWindowsHookExW(WH_KEYBOARD_LL, Some(ll_keyboard), std::ptr::null_mut(), 0)
        };
        if hook.is_null() {
            return Err(std::io::Error::last_os_error());
        }
        Ok(StartKeyHook {
            hook,
            filter: StartKeyFilter::new(Arc::new(Env::live())),
            _thread_bound: PhantomData,
        })
    }

    /// The events the hook queued since the last call, through the filter,
    /// oldest first.
    pub fn poll(&mut self) -> Vec<StartKeyEvent> {
        let events: Vec<RawKeyEvent> = RAW.with(|q| q.borrow_mut().drain(..).collect());
        events
            .into_iter()
            .filter_map(|ev| self.filter.on_key(ev))
            .collect()
    }
}

impl Drop for StartKeyHook {
    fn drop(&mut self) {
        // SAFETY: the hook we installed.
        unsafe { UnhookWindowsHookEx(self.hook) };
        RAW.with(|q| q.borrow_mut().clear());
    }
}
