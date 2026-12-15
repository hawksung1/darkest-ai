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
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{
    CloseHandle, HANDLE, HWND, INVALID_HANDLE_VALUE, LPARAM, LRESULT, WPARAM,
};
use windows_sys::Win32::Security::{
    GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation,
};
use windows_sys::Win32::System::Console::SetConsoleCtrlHandler;
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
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
    CallNextHookEx, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
    GetForegroundWindow, GetWindowThreadProcessId, HC_ACTION, HHOOK, HWND_MESSAGE, IsIconic,
    KBDLLHOOKSTRUCT, LLKHF_INJECTED, LLKHF_LOWER_IL_INJECTED, LLMHF_INJECTED,
    LLMHF_LOWER_IL_INJECTED, MSG, MSLLHOOKSTRUCT, MsgWaitForMultipleObjects, PM_REMOVE,
    PeekMessageW, QS_ALLINPUT, RegisterClassExW, SetWindowsHookExW, TranslateMessage,
    UnhookWindowsHookEx, WH_KEYBOARD_LL, WH_MOUSE_LL, WM_HOTKEY, WM_KEYDOWN, WM_KEYUP,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL,
    WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SYSKEYDOWN, WM_SYSKEYUP, WM_XBUTTONDOWN, WM_XBUTTONUP,
    WNDCLASSEXW,
};
use windows_sys::core::BOOL;

use crate::control::{
    EmergencyStop, Env, GAME_PROCESS_NAMES, Gate, GestureFilter, HotkeyService, RawKeyEvent,
    RawMouseEvent, StartKeyEvent, StartKeyFilter, UserGesture, UserMouseWatch, is_relevant_vk,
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

thread_local! {
    /// Set on a dedicated hook thread: the hook procedure then sends events
    /// straight to this channel (never blocking: `try_send`) instead of
    /// queueing them in [`RAW`].
    static SINK: RefCell<Option<SyncSender<RawKeyEvent>>> = const { RefCell::new(None) };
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
            // Review D-081 A1/A2: only the keys our filters can use leave the
            // procedure (F-keys of the hotkey table, the stop keys and the
            // modifiers); every other key code is dropped here, so no
            // typed text is ever queued or seen by this crate.
            if is_relevant_vk(ev.vk) {
                let sent = SINK.with(|s| {
                    s.try_borrow().ok().is_some_and(|s| {
                        s.as_ref().is_some_and(|tx| {
                            // Full or closed: the event is dropped (fail
                            // closed), the procedure never waits.
                            let _ = tx.try_send(ev);
                            true
                        })
                    })
                });
                if !sent {
                    RAW.with(|q| {
                        if let Ok(mut q) = q.try_borrow_mut()
                            && q.len() < RAW_QUEUE_MAX
                        {
                            q.push_back(ev);
                        }
                    });
                }
            }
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

/// State shared between a [`StartKeyHook`] and its thread.
#[derive(Debug)]
struct HookShared {
    stop: AtomicBool,
    /// The thread installed the hook and has not exited.
    alive: AtomicBool,
    /// Milliseconds since `since` at the thread's last wake-up.
    beat_ms: AtomicU64,
}

/// Clears `alive` when the thread ends for any reason, panic included.
struct AliveGuard(Arc<HookShared>);

impl Drop for AliveGuard {
    fn drop(&mut self) {
        self.0.alive.store(false, Ordering::SeqCst);
    }
}

/// A hook thread that does not wake for this long counts as dead.
const HOOK_BEAT_MAX_MS: u64 = 2_000;

/// How long the hook thread sleeps between checks of its stop flag.
const HOOK_WAIT_MS: u32 = 50;

fn hook_thread(
    tx: SyncSender<RawKeyEvent>,
    ready: std::sync::mpsc::Sender<std::io::Result<()>>,
    shared: Arc<HookShared>,
    since: Instant,
) {
    SINK.with(|s| *s.borrow_mut() = Some(tx));
    // SAFETY: a valid procedure; LL hooks need no module handle when the
    // procedure is in this process.
    let hook =
        unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(ll_keyboard), std::ptr::null_mut(), 0) };
    if hook.is_null() {
        let _ = ready.send(Err(std::io::Error::last_os_error()));
        return;
    }
    shared.alive.store(true, Ordering::SeqCst);
    let _alive = AliveGuard(Arc::clone(&shared));
    let _ = ready.send(Ok(()));
    while !shared.stop.load(Ordering::SeqCst) {
        shared
            .beat_ms
            .store(since.elapsed().as_millis() as u64, Ordering::SeqCst);
        // SAFETY: waiting for messages (this also services the low-level
        // hook callbacks, which Windows delivers to this thread) and a
        // standard message pump with a valid MSG out-parameter.
        unsafe {
            MsgWaitForMultipleObjects(0, std::ptr::null(), 0, HOOK_WAIT_MS, QS_ALLINPUT);
            let mut msg: MSG = std::mem::zeroed();
            while PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
    // SAFETY: the hook we installed on this thread.
    unsafe { UnhookWindowsHookEx(hook) };
}

/// D-081 (F10 = start): a listen-only `WH_KEYBOARD_LL` hook on its OWN
/// thread (review S1: the overlay thread can stall on a capture, and Windows
/// delays every keystroke system-wide while a low-level hook thread does not
/// answer, and removes the hook silently after `LowLevelHooksTimeout`). The
/// hook thread only pumps messages and forwards the relevant raw events over
/// a bounded channel; [`StartKeyHook::poll`] runs them through the
/// [`StartKeyFilter`] on the caller's thread. It never swallows a key and
/// sends no input. [`StartKeyHook::is_alive`] is false once the thread
/// exited or stopped waking (the heartbeat's `f10_enabled`). Windows can still
/// remove a hook silently after a timeout; that is not detectable from here
/// (docs/design/f10-start.md, known limits).
#[derive(Debug)]
pub struct StartKeyHook {
    rx: Receiver<RawKeyEvent>,
    filter: StartKeyFilter,
    shared: Arc<HookShared>,
    since: Instant,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl StartKeyHook {
    /// Starts the hook thread and waits until the hook is installed.
    pub fn install() -> std::io::Result<StartKeyHook> {
        let (tx, rx) = sync_channel(256);
        let (ready_tx, ready_rx) = std::sync::mpsc::channel();
        let shared = Arc::new(HookShared {
            stop: AtomicBool::new(false),
            alive: AtomicBool::new(false),
            beat_ms: AtomicU64::new(0),
        });
        let since = Instant::now();
        let thread = {
            let shared = Arc::clone(&shared);
            std::thread::Builder::new()
                .name("dd-f10-hook".into())
                .spawn(move || hook_thread(tx, ready_tx, shared, since))?
        };
        match ready_rx.recv_timeout(Duration::from_secs(5)) {
            Ok(Ok(())) => Ok(StartKeyHook {
                rx,
                filter: StartKeyFilter::new(Arc::new(Env::live())),
                shared,
                since,
                thread: Some(thread),
            }),
            Ok(Err(e)) => {
                let _ = thread.join();
                Err(e)
            }
            Err(_) => {
                shared.stop.store(true, Ordering::SeqCst);
                Err(std::io::Error::other("the F10 hook thread did not start"))
            }
        }
    }

    /// The hook thread runs and woke up recently.
    pub fn is_alive(&self) -> bool {
        let now = self.since.elapsed().as_millis() as u64;
        self.shared.alive.load(Ordering::SeqCst)
            && now.saturating_sub(self.shared.beat_ms.load(Ordering::SeqCst)) <= HOOK_BEAT_MAX_MS
    }

    /// The events the hook forwarded since the last call, through the
    /// filter, oldest first.
    pub fn poll(&mut self) -> Vec<StartKeyEvent> {
        let mut out = Vec::new();
        // Empty and Disconnected both end the drain; liveness is `is_alive`.
        while let Ok(ev) = self.rx.try_recv() {
            out.extend(self.filter.on_key(ev));
        }
        out
    }
}

impl Drop for StartKeyHook {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

thread_local! {
    /// Set on the safety thread: where the mouse hook procedure records the
    /// user's mouse events (timestamps only).
    static MOUSE: RefCell<Option<UserMouseWatch>> = const { RefCell::new(None) };
}

unsafe extern "system" fn ll_mouse(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 && lparam != 0 {
        let msg = wparam as u32;
        let relevant = matches!(
            msg,
            WM_MOUSEMOVE
                | WM_LBUTTONDOWN
                | WM_LBUTTONUP
                | WM_RBUTTONDOWN
                | WM_RBUTTONUP
                | WM_MBUTTONDOWN
                | WM_MBUTTONUP
                | WM_XBUTTONDOWN
                | WM_XBUTTONUP
                | WM_MOUSEWHEEL
        );
        if relevant {
            // SAFETY: for WH_MOUSE_LL with HC_ACTION, lparam points to an
            // MSLLHOOKSTRUCT valid for this call.
            let m = unsafe { &*(lparam as *const MSLLHOOKSTRUCT) };
            // SAFETY: no arguments.
            let age = unsafe { GetTickCount() }.wrapping_sub(m.time);
            let now = Instant::now();
            let at = now
                .checked_sub(Duration::from_millis(u64::from(age)))
                .unwrap_or(now);
            // Only the time and the injected flags are kept: no position, no
            // button, nothing the user typed.
            let ev = RawMouseEvent {
                injected: m.flags & (LLMHF_INJECTED | LLMHF_LOWER_IL_INJECTED) != 0,
                extra_info: m.dwExtraInfo,
                at,
            };
            MOUSE.with(|w| {
                if let Ok(w) = w.try_borrow()
                    && let Some(w) = w.as_ref()
                {
                    w.feed(ev);
                }
            });
        }
    }
    // SAFETY: pass the event on unchanged; we never swallow mouse events.
    unsafe { CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam) }
}

unsafe extern "system" fn safety_wndproc(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: forwarding the unchanged arguments of this window procedure.
    unsafe { DefWindowProcW(h, msg, w, l) }
}

/// Window class of the message-only window that owns the stop hotkeys.
const SAFETY_CLASS: &str = "DdAdvisorSafety";

/// Creates the hidden message-only window on the calling thread.
fn create_message_window() -> Result<HWND, std::io::Error> {
    let class: Vec<u16> = SAFETY_CLASS
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    // SAFETY: the class struct and strings outlive the calls; the window
    // procedure has the required signature. Registering twice fails with
    // ERROR_CLASS_ALREADY_EXISTS, which CreateWindowExW then tolerates.
    unsafe {
        let inst = GetModuleHandleW(std::ptr::null());
        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: 0,
            lpfnWndProc: Some(safety_wndproc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: inst,
            hIcon: std::ptr::null_mut(),
            hCursor: std::ptr::null_mut(),
            hbrBackground: std::ptr::null_mut(),
            lpszMenuName: std::ptr::null(),
            lpszClassName: class.as_ptr(),
            hIconSm: std::ptr::null_mut(),
        };
        RegisterClassExW(&wc);
        let hwnd = CreateWindowExW(
            0,
            class.as_ptr(),
            class.as_ptr(),
            0,
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            std::ptr::null_mut(),
            inst,
            std::ptr::null(),
        );
        if hwnd.is_null() {
            return Err(std::io::Error::last_os_error());
        }
        Ok(hwnd)
    }
}

/// Everything the safety thread owns, torn down by `Drop` on every exit path
/// (including a panic): the heartbeat is cleared first, so the gate's
/// preconditions fail at once.
struct SafetyThreadState {
    hwnd: HWND,
    hotkeys: Option<StopHotkeys>,
    keyboard: Option<KeyboardHook>,
    mouse_hook: HHOOK,
    service: HotkeyService,
    mouse: UserMouseWatch,
}

impl Drop for SafetyThreadState {
    fn drop(&mut self) {
        self.service.stopped();
        self.mouse.set_installed(false);
        if !self.mouse_hook.is_null() {
            // SAFETY: the hook we installed on this thread.
            unsafe { UnhookWindowsHookEx(self.mouse_hook) };
        }
        drop(self.keyboard.take());
        drop(self.hotkeys.take());
        MOUSE.with(|w| *w.borrow_mut() = None);
        if !self.hwnd.is_null() {
            // SAFETY: the window this thread created.
            unsafe { DestroyWindow(self.hwnd) };
        }
    }
}

/// Loop interval of the safety thread. The heartbeat the gate wants is at
/// most [`crate::control::HEARTBEAT_MAX_AGE`] old, so the loop wakes every
/// 50 ms.
const SAFETY_WAIT_MS: u32 = 50;

/// What the safety thread is handed when it starts.
struct SafetyParts {
    stop: EmergencyStop,
    hotkeys: HotkeyService,
    gestures: GestureFilter,
    mouse: UserMouseWatch,
    tx: SyncSender<UserGesture>,
    ready: std::sync::mpsc::Sender<std::io::Result<()>>,
    shared: Arc<HookShared>,
    since: Instant,
}

fn safety_thread(p: SafetyParts) {
    let SafetyParts {
        stop,
        hotkeys,
        mut gestures,
        mouse,
        tx,
        ready,
        shared,
        since,
    } = p;
    let hwnd = match create_message_window() {
        Ok(h) => h,
        Err(e) => {
            let _ = ready.send(Err(e));
            return;
        }
    };
    let mut st = SafetyThreadState {
        hwnd,
        hotkeys: None,
        keyboard: None,
        mouse_hook: std::ptr::null_mut(),
        service: hotkeys,
        mouse: mouse.clone(),
    };
    // 1. every emergency-stop chord; any failure means no automation at all.
    // SAFETY: `hwnd` is a live window owned by this thread, whose message
    // loop below forwards `WM_HOTKEY` to `on_hotkey`.
    match unsafe { StopHotkeys::register(hwnd, &stop, &st.service) } {
        Ok(h) => st.hotkeys = Some(h),
        Err(vk) => {
            let _ = ready.send(Err(std::io::Error::other(format!(
                "stop key with virtual-key code {vk:#x} could not be registered (another program owns it)"
            ))));
            return;
        }
    }
    // 2. the hardware-only confirm gesture hook.
    match KeyboardHook::install(&st.service) {
        Ok(k) => st.keyboard = Some(k),
        Err(e) => {
            let _ = ready.send(Err(e));
            return;
        }
    }
    // 3. the listen-only mouse hook (P-5).
    MOUSE.with(|w| *w.borrow_mut() = Some(mouse.clone()));
    // SAFETY: a valid procedure; LL hooks need no module handle when the
    // procedure is in this process.
    st.mouse_hook =
        unsafe { SetWindowsHookExW(WH_MOUSE_LL, Some(ll_mouse), std::ptr::null_mut(), 0) };
    if st.mouse_hook.is_null() {
        let _ = ready.send(Err(std::io::Error::last_os_error()));
        return;
    }
    mouse.set_installed(true);
    shared.alive.store(true, Ordering::SeqCst);
    let _alive = AliveGuard(Arc::clone(&shared));
    let _ = ready.send(Ok(()));
    while !shared.stop.load(Ordering::SeqCst) {
        shared
            .beat_ms
            .store(since.elapsed().as_millis() as u64, Ordering::SeqCst);
        st.service.heartbeat();
        mouse.beat();
        // SAFETY: waiting for messages (this also services the low-level
        // hook callbacks, which Windows delivers to this thread) and a
        // standard message pump with a valid MSG out-parameter.
        unsafe {
            MsgWaitForMultipleObjects(0, std::ptr::null(), 0, SAFETY_WAIT_MS, QS_ALLINPUT);
            let mut msg: MSG = std::mem::zeroed();
            while PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                if msg.message == WM_HOTKEY {
                    if let Some(h) = st.hotkeys.as_ref() {
                        h.on_hotkey(msg.wParam as i32);
                    }
                    continue;
                }
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        // Gestures the keyboard hook queued, through the filter (which also
        // latches the stop for any stop chord).
        for g in drain_gestures(&mut gestures) {
            // Full channel: the gesture is dropped (fail closed).
            let _ = tx.try_send(g);
        }
    }
}

/// The safety thread (P-5 and the wiring of the gate's preconditions): one
/// dedicated thread that owns a hidden message-only window and, on it,
///
/// * the emergency-stop hotkeys (`RegisterHotKey`, every chord; if any is
///   taken the service does not start and the gate never opens),
/// * the hardware-only `WH_KEYBOARD_LL` gesture hook (turns a hardware F9
///   into a [`UserGesture`]; injected keys never do),
/// * the listen-only `WH_MOUSE_LL` hook that timestamps the USER's mouse
///   events ([`UserMouseWatch`]; injected events and our own tag ignored),
/// * the gate's heartbeat every 50 ms.
///
/// It sends no input and swallows no event. Dropping the service stops the
/// thread, which clears the heartbeat (the gate's preconditions then fail
/// at once), unregisters the hotkeys and unhooks both hooks. Windows can
/// remove a low-level hook silently after a callback timeout; that is not
/// detectable from here: no gesture then arrives, so nothing needing a
/// confirm can run (fail closed); the mouse watch would simply stop seeing
/// the user, which the beat cannot tell. That residual risk of the mouse
/// hook alone is covered by the user-activity rule (`GetLastInputInfo`) the
/// Actuator still applies.
#[derive(Debug)]
pub struct SafetyService {
    rx: Receiver<UserGesture>,
    mouse: UserMouseWatch,
    shared: Arc<HookShared>,
    since: Instant,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl SafetyService {
    /// Starts the thread and waits until every hook is installed. The
    /// emergency stop, heartbeat and gesture filter come out of the
    /// [`SafetyRoot`](crate::control::SafetyRoot) (their only owner).
    pub fn start(
        stop: EmergencyStop,
        hotkeys: HotkeyService,
        gestures: GestureFilter,
    ) -> std::io::Result<SafetyService> {
        let (tx, rx) = sync_channel(16);
        let (ready_tx, ready_rx) = std::sync::mpsc::channel();
        let shared = Arc::new(HookShared {
            stop: AtomicBool::new(false),
            alive: AtomicBool::new(false),
            beat_ms: AtomicU64::new(0),
        });
        let since = Instant::now();
        let mouse = UserMouseWatch::new();
        let thread = {
            let parts = SafetyParts {
                stop,
                hotkeys,
                gestures,
                mouse: mouse.clone(),
                tx,
                ready: ready_tx,
                shared: Arc::clone(&shared),
                since,
            };
            std::thread::Builder::new()
                .name("dd-safety".into())
                .spawn(move || safety_thread(parts))?
        };
        match ready_rx.recv_timeout(Duration::from_secs(5)) {
            Ok(Ok(())) => Ok(SafetyService {
                rx,
                mouse,
                shared,
                since,
                thread: Some(thread),
            }),
            Ok(Err(e)) => {
                let _ = thread.join();
                Err(e)
            }
            Err(_) => {
                shared.stop.store(true, Ordering::SeqCst);
                Err(std::io::Error::other("the safety thread did not start"))
            }
        }
    }

    /// The user's mouse activity (clone it to the Actuator).
    pub fn mouse(&self) -> UserMouseWatch {
        self.mouse.clone()
    }

    /// The thread runs and woke up recently.
    pub fn is_alive(&self) -> bool {
        let now = self.since.elapsed().as_millis() as u64;
        self.shared.alive.load(Ordering::SeqCst)
            && now.saturating_sub(self.shared.beat_ms.load(Ordering::SeqCst)) <= HOOK_BEAT_MAX_MS
    }

    /// The hardware confirm gestures since the last call, oldest first.
    pub fn poll(&self) -> Vec<UserGesture> {
        let mut out = Vec::new();
        while let Ok(g) = self.rx.try_recv() {
            out.push(g);
        }
        out
    }
}

impl Drop for SafetyService {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

// ---------------------------------------------------------------------------
// Console close (review A4 of PR #86).

/// The gate whose input a console event must release.
static CONSOLE_GATE: OnceLock<Arc<Gate>> = OnceLock::new();

/// How long the console handler waits for a click in flight to finish and
/// its held button to come up. The watchdog releases within milliseconds of
/// the stop; Windows gives a console handler about five seconds on a close.
pub const CONSOLE_RELEASE_WAIT: Duration = Duration::from_millis(1500);

/// Runs on a thread the OS creates for Ctrl+C, Ctrl+Break and console
/// close (logoff and shutdown events are delivered to services only, so an
/// interactive process hears of them as `WM_QUERYENDSESSION` /
/// `WM_ENDSESSION` in the overlay window: [`session_ending`]). Latches the
/// stop and waits for the release; then returns FALSE so the default handler
/// still ends the process (the user wanted it to end). Sends no input.
unsafe extern "system" fn console_ctrl(_ctrl_type: u32) -> BOOL {
    if let Some(gate) = CONSOLE_GATE.get() {
        let _ = gate.stop_and_wait_released(CONSOLE_RELEASE_WAIT);
    }
    0
}

/// Called from the overlay window procedure on `WM_QUERYENDSESSION` and
/// `WM_ENDSESSION` (logoff, shutdown, restart; review A-c of PR #86): the
/// same stop-and-release as the console handler. A no-op when no live
/// Actuator installed it. Idempotent, sends no input.
pub fn session_ending() {
    if let Some(gate) = CONSOLE_GATE.get() {
        let _ = gate.stop_and_wait_released(CONSOLE_RELEASE_WAIT);
    }
}

/// Installs the console control handler: from now on Ctrl+C, closing the
/// console window (and, through [`session_ending`], logoff and shutdown) latch the emergency stop and release
/// any held button or in-flight click before the process ends (a button
/// still down when the process dies would stay down in the game). Live
/// `--act` only; idempotent. Unverified on the PC until the first run
/// (`docs/phase0-recon.md`, act wiring W-steps).
pub fn install_console_stop(gate: Arc<Gate>) -> std::io::Result<()> {
    let _ = CONSOLE_GATE.set(gate);
    // SAFETY: registers a plain function pointer for the process lifetime;
    // `console_ctrl` touches only a `OnceLock` and the gate's atomics.
    let ok = unsafe { SetConsoleCtrlHandler(Some(console_ctrl), 1) };
    if ok == 0 {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(())
    }
}

/// Process ids of every running process whose executable file name is
/// `exe_name` (case-insensitive), from a process snapshot (review F1 of
/// PR #86: `--act` must not start while another dd-advisor runs, because
/// the PC helpers trust one advisor's heartbeat). Names only, no process
/// is opened. `Err` when the snapshot cannot be taken (the caller refuses
/// to start: fail closed).
pub fn process_ids_named(exe_name: &str) -> std::io::Result<Vec<u32>> {
    let mut out = Vec::new();
    // SAFETY: the snapshot handle is closed on every path; the entry has
    // its size set as the API requires.
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return Err(std::io::Error::last_os_error());
        }
        let mut e: PROCESSENTRY32W = std::mem::zeroed();
        e.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut ok = Process32FirstW(snap, &mut e) != 0;
        while ok {
            let len = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(0);
            if String::from_utf16_lossy(&e.szExeFile[..len]).eq_ignore_ascii_case(exe_name) {
                out.push(e.th32ProcessID);
            }
            ok = Process32NextW(snap, &mut e) != 0;
        }
        CloseHandle(snap);
    }
    Ok(out)
}
