//! A fake world for tests of the wiring (this crate's and the entry
//! point's): the fake operating system of `dd_ui::control::testing`, a
//! recording input backend, and a host whose cursor is wherever the last
//! recorded move put it. Nothing here can send input.

use std::sync::atomic::{AtomicU32, Ordering};

use dd_act::geometry::{ClientGeometry, ScreenRect};
use dd_act::host::WindowFacts;
use dd_ui::control::InputEvent;
use dd_ui::control::testing::{Harness, RecordingBackend, Remote};

use super::*;

pub const PID: u32 = 777;
pub const START_KEY: u64 = 9;

#[derive(Debug)]
pub struct FakeHost {
    pub backend: Arc<RecordingBackend>,
    pub window: Mutex<Result<WindowFacts, String>>,
}

impl Host for FakeHost {
    fn window(&self) -> Result<WindowFacts, String> {
        self.window.lock().unwrap().clone()
    }
    fn user_idle(&self) -> Option<Duration> {
        Some(Duration::from_secs(300))
    }
    fn pid_at(&self, _x: i32, _y: i32) -> Option<u32> {
        Some(PID)
    }
    fn cursor_pos(&self) -> Option<(i32, i32)> {
        // the fake cursor is where our last MoveTo put it
        self.backend.events().iter().rev().find_map(|e| match e {
            InputEvent::MoveTo { x, y } => Some((*x, *y)),
            _ => None,
        })
    }
}

/// A foreground game window of the measured size.
pub fn window() -> WindowFacts {
    WindowFacts {
        pid: PID,
        start_key: START_KEY,
        image_ok: true,
        foreground: true,
        minimized: false,
        per_monitor_aware: true,
        geometry: ClientGeometry {
            origin: (100, 50),
            width: 1280,
            height: 720,
        },
        virtual_screen: ScreenRect {
            left: 0,
            top: 0,
            width: 1920,
            height: 1080,
        },
    }
}

/// A pass decision at `pct` percent for the combat screen (the entry point's
/// tests may not name `dd_act`, so the input is built here).
pub fn pass_input(pct: u8) -> ActInput {
    let a = Action::new("pass");
    ActInput {
        screen: Screen::Combat,
        sub: None,
        obs: Observation::empty(Phase::Combat),
        legal: vec![a.clone()],
        ranked: vec![RankedAction::new(a, 1.0)],
        lookups: Lookups::default(),
        pcts: vec![("ui.pass".into(), pct)],
        selected_slot: None,
    }
}

/// Run facts that open the first-click route of the fake world.
pub fn open_run_gate() -> RunGate {
    RunGate {
        first_click_ok: true,
        popup_anchor: None,
        identity: Some((PID, START_KEY)),
        party_ok: true,
        hud_visible: true,
        service_alive: true,
    }
}

static NEXT: AtomicU32 = AtomicU32::new(0);

/// A controller over the fake world.
#[derive(Debug)]
pub struct TestRig {
    pub ctl: ActController,
    /// The fake host: set its window to move the foreground elsewhere.
    pub host: Arc<FakeHost>,
    pub remote: Remote,
    pub backend: Arc<RecordingBackend>,
    pub stop: EmergencyStop,
    pub mouse: UserMouseWatch,
    pub gate: Arc<Gate>,
    pub dir: PathBuf,
    pub stop_file: PathBuf,
    pub cleanup: Cleanup,
}

/// Removes the rig's temporary folder when dropped.
#[derive(Debug)]
pub struct Cleanup(PathBuf);

impl Drop for Cleanup {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Builds a controller for `mode` over the fake world (every environment
/// precondition satisfied; the screen is reported by the controller).
pub fn build(mode: ActMode, auto: bool) -> TestRig {
    let (h, backend) = Harness::recording();
    let det = h.detach();
    det.remote.ready();
    let n = NEXT.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("dd-actwire-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let stop_file = dir.join("STOP");
    let mouse = UserMouseWatch::for_test(Duration::from_secs(300));
    let host = Arc::new(FakeHost {
        backend: backend.clone(),
        window: Mutex::new(Ok(window())),
    });
    let gate = det.gate.clone();
    let stop = det.stop.clone();
    let ctl = ActController::new(
        ActFlags { mode, auto },
        ActEnv {
            host: host.clone(),
            mouse: mouse.clone(),
            stop_file: StopFile::new(stop_file.clone()),
            log_dir: dir.join("logs"),
            profile: 1,
        },
        LiveParts {
            stop: det.stop,
            gate: det.gate,
            clock: det.clock,
            screen: det.screen,
            slot: det.slot,
            reset: det.reset,
        },
    )
    .unwrap();
    // keep `dd_ui` and `dd_act` names out of the callers' way
    let _ = ScreenRect::contains;
    TestRig {
        ctl,
        host,
        remote: det.remote,
        backend,
        stop,
        mouse,
        gate,
        cleanup: Cleanup(dir.clone()),
        dir,
        stop_file,
    }
}
