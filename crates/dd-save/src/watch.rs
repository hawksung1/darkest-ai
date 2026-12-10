//! A read-only watcher that reports which `persist.*.json` files changed and
//! when, for the save-timing work (experiments E3/E4 in the roadmap).
//!
//! The game rewrites several save files within milliseconds of each other. The
//! raw OS notifications (`notify`) are therefore passed through a [`Debouncer`]:
//! per file, events are merged until the file has been quiet for the debounce
//! interval, then one [`SaveChange`] is reported. Timestamps are
//! [`Instant`]s (monotonic, immune to wall-clock changes) plus the offset from
//! the watcher's start, which is easy to log.
//!
//! The watcher only observes: it opens no save file, writes nothing, and a
//! [`SaveFolder`] (which has passed the `profile_0` guard) is the only way to
//! create one.
//!
//! # Errors are never dropped
//!
//! The OS backend can report two things besides ordinary events: an error
//! (`notify::Error`), and a "rescan" notice meaning that events were lost (the
//! inotify queue or the Windows `ReadDirectoryChangesW` buffer overflowed).
//! Both are surfaced by [`SaveWatcher::next_changes`] as `Err`:
//! [`WatchError::Backend`] and [`WatchError::EventsLost`]. After either, a
//! consumer must treat every save file as possibly changed and re-read them
//! all ([`WatchError::requires_rescan`]); waiting for the next event could wait
//! forever for a change that already happened. Changes that were already
//! debounced are not lost: they are returned by the next call.

use std::collections::{BTreeMap, VecDeque};
use std::fmt;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use notify::event::{AccessKind, AccessMode};
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};

use crate::folder::{FolderError, SaveFolder, SaveKind};

/// Default quiet interval before a change is reported.
pub const DEFAULT_DEBOUNCE: Duration = Duration::from_millis(50);

/// What happened to a file, summarised over a burst of events.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChangeKind {
    /// The file appeared or was modified.
    Written,
    /// The file was removed (and not recreated within the burst).
    Removed,
}

/// One debounced change to a save file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SaveChange {
    /// File name, `persist.<kind>.json`.
    pub file: String,
    /// Classified kind.
    pub kind: SaveKind,
    /// Final state of the burst.
    pub change: ChangeKind,
    /// When the first event of the burst arrived (monotonic).
    pub first_event: Instant,
    /// When the last event of the burst arrived (monotonic).
    pub last_event: Instant,
    /// Number of raw events merged into this change.
    pub raw_events: u32,
}

impl SaveChange {
    /// `first_event` as an offset from `epoch` (the watcher start).
    pub fn first_event_since(&self, epoch: Instant) -> Duration {
        self.first_event.saturating_duration_since(epoch)
    }
}

#[derive(Debug)]
struct Pending {
    first: Instant,
    last: Instant,
    count: u32,
    change: ChangeKind,
}

/// Merges bursts of events per file. Pure: time is passed in, which makes it
/// testable without sleeping.
#[derive(Debug)]
pub struct Debouncer {
    quiet: Duration,
    pending: BTreeMap<String, Pending>,
}

impl Debouncer {
    /// A debouncer reporting a file once it has been quiet for `quiet`.
    pub fn new(quiet: Duration) -> Self {
        Debouncer {
            quiet,
            pending: BTreeMap::new(),
        }
    }

    /// Record a raw event for `file` at time `at`.
    pub fn push(&mut self, file: &str, change: ChangeKind, at: Instant) {
        match self.pending.get_mut(file) {
            Some(p) => {
                p.last = at.max(p.last);
                p.count += 1;
                p.change = change;
            }
            None => {
                self.pending.insert(
                    file.to_owned(),
                    Pending {
                        first: at,
                        last: at,
                        count: 1,
                        change,
                    },
                );
            }
        }
    }

    /// Changes whose files have been quiet since `now - quiet`, oldest first.
    pub fn poll(&mut self, now: Instant) -> Vec<SaveChange> {
        let ready: Vec<String> = self
            .pending
            .iter()
            .filter(|(_, p)| now.saturating_duration_since(p.last) >= self.quiet)
            .map(|(name, _)| name.clone())
            .collect();
        let mut out: Vec<SaveChange> = ready
            .into_iter()
            .filter_map(|name| {
                let p = self.pending.remove(&name)?;
                Some(SaveChange {
                    kind: SaveKind::from_file_name(&name),
                    file: name,
                    change: p.change,
                    first_event: p.first,
                    last_event: p.last,
                    raw_events: p.count,
                })
            })
            .collect();
        out.sort_by_key(|c| (c.first_event, c.file.clone()));
        out
    }

    /// When the next pending change becomes ready, if any.
    pub fn next_deadline(&self) -> Option<Instant> {
        self.pending.values().map(|p| p.last + self.quiet).min()
    }

    /// Whether nothing is waiting.
    pub fn is_idle(&self) -> bool {
        self.pending.is_empty()
    }
}

/// Errors from the watcher.
#[derive(Debug)]
pub enum WatchError {
    /// The OS watcher could not be created or attached to the folder.
    Notify(notify::Error),
    /// The folder failed the `profile_0` check (it may have been retargeted
    /// since it was opened).
    Folder(FolderError),
    /// The OS watcher reported an error while running. Events may have been
    /// lost: re-read every save file.
    Backend(notify::Error),
    /// The OS said events were lost (queue or buffer overflow, "rescan"). Any
    /// save file may have changed: re-read every one.
    EventsLost,
    /// The event channel closed (the OS watcher stopped).
    Disconnected,
}

impl WatchError {
    /// Whether the consumer must re-read all save files after this error
    /// because a change may have been missed.
    pub fn requires_rescan(&self) -> bool {
        matches!(self, WatchError::Backend(_) | WatchError::EventsLost)
    }
}

impl fmt::Display for WatchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WatchError::Notify(e) => write!(f, "cannot watch the save folder: {e}"),
            WatchError::Folder(e) => write!(f, "refusing to watch the save folder: {e}"),
            WatchError::Backend(e) => {
                write!(
                    f,
                    "the file watcher reported an error (re-read all saves): {e}"
                )
            }
            WatchError::EventsLost => {
                f.write_str("the file watcher lost events (overflow); re-read all saves")
            }
            WatchError::Disconnected => f.write_str("the file watcher stopped"),
        }
    }
}

impl std::error::Error for WatchError {}

impl From<notify::Error> for WatchError {
    fn from(e: notify::Error) -> Self {
        WatchError::Notify(e)
    }
}

impl From<FolderError> for WatchError {
    fn from(e: FolderError) -> Self {
        WatchError::Folder(e)
    }
}

/// What the OS callback hands to the consuming side.
enum RawMsg {
    Change {
        at: Instant,
        file: String,
        change: ChangeKind,
    },
    /// An error from the backend.
    Error(notify::Error),
    /// A rescan notice: events were lost.
    Lost,
}

/// Turn one backend result into messages. Pure, so the error and overflow
/// paths are unit-tested without an OS watcher.
fn translate(res: notify::Result<Event>, at: Instant) -> Vec<RawMsg> {
    match res {
        Err(e) => vec![RawMsg::Error(e)],
        Ok(event) => {
            let mut out = Vec::new();
            // A rescan notice is `EventKind::Other` with a flag, and has no
            // paths: it must be checked before the kind is classified.
            if event.need_rescan() {
                out.push(RawMsg::Lost);
            }
            out.extend(
                classify(&event)
                    .into_iter()
                    .map(|(file, change)| RawMsg::Change { at, file, change }),
            );
            out
        }
    }
}

/// Maximum errors queued between two calls to `next_changes`. Beyond it the
/// excess is collapsed into one "events lost" notice (and counted), never
/// silently discarded.
const MAX_QUEUED_ERRORS: usize = 64;

/// The consuming side: debouncing plus the queue of errors still to report.
struct Core {
    rx: Receiver<RawMsg>,
    debouncer: Debouncer,
    errors: VecDeque<notify::Error>,
    lost: bool,
    collapsed_errors: u64,
}

impl Core {
    fn new(rx: Receiver<RawMsg>, debounce: Duration) -> Self {
        Core {
            rx,
            debouncer: Debouncer::new(debounce),
            errors: VecDeque::new(),
            lost: false,
            collapsed_errors: 0,
        }
    }

    fn absorb(&mut self, msg: RawMsg) {
        match msg {
            RawMsg::Change { at, file, change } => self.debouncer.push(&file, change, at),
            RawMsg::Lost => self.lost = true,
            RawMsg::Error(e) => {
                if self.errors.len() < MAX_QUEUED_ERRORS {
                    self.errors.push_back(e);
                } else {
                    self.collapsed_errors += 1;
                    self.lost = true;
                }
            }
        }
    }

    fn next_error(&mut self) -> Option<WatchError> {
        if let Some(e) = self.errors.pop_front() {
            return Some(WatchError::Backend(e));
        }
        if std::mem::take(&mut self.lost) {
            return Some(WatchError::EventsLost);
        }
        None
    }

    fn next_changes(&mut self, timeout: Duration) -> Result<Vec<SaveChange>, WatchError> {
        let give_up = Instant::now() + timeout;
        loop {
            while let Ok(msg) = self.rx.try_recv() {
                self.absorb(msg);
            }
            // Errors first: they mean the consumer must rescan. Debounced
            // changes stay queued and come out on the next call.
            if let Some(e) = self.next_error() {
                return Err(e);
            }
            let now = Instant::now();
            let ready = self.debouncer.poll(now);
            if !ready.is_empty() || now >= give_up {
                return Ok(ready);
            }
            // Sleep until the earlier of: end of timeout, next debounce deadline.
            let wake = self
                .debouncer
                .next_deadline()
                .map_or(give_up, |d| d.min(give_up));
            match self.rx.recv_timeout(wake.saturating_duration_since(now)) {
                Ok(msg) => self.absorb(msg),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    // Report what is already known before the stop.
                    if let Some(e) = self.next_error() {
                        return Err(e);
                    }
                    return Err(WatchError::Disconnected);
                }
            }
        }
    }
}

/// Watches one save folder (non-recursively).
pub struct SaveWatcher {
    // Held to keep the OS watch alive.
    _watcher: RecommendedWatcher,
    core: Core,
    epoch: Instant,
}

impl fmt::Debug for SaveWatcher {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SaveWatcher")
            .field("debouncer", &self.core.debouncer)
            .field("epoch", &self.epoch)
            .finish_non_exhaustive()
    }
}

impl SaveWatcher {
    /// Start watching `folder`. The folder is checked against `profile_0`
    /// again first (see [`SaveFolder::verify`]).
    pub fn new(folder: &SaveFolder, debounce: Duration) -> Result<Self, WatchError> {
        folder.verify()?;
        let (tx, rx) = mpsc::channel();
        let mut watcher = notify::recommended_watcher(move |res: notify::Result<Event>| {
            // Stamp on arrival: this is the monotonic time we report.
            let at = Instant::now();
            for msg in translate(res, at) {
                // The receiver may be gone during shutdown; that is fine.
                let _ = tx.send(msg);
            }
        })?;
        watcher.watch(folder.path(), RecursiveMode::NonRecursive)?;
        Ok(SaveWatcher {
            _watcher: watcher,
            core: Core::new(rx, debounce),
            epoch: Instant::now(),
        })
    }

    /// The instant the watcher started; offsets in logs are relative to it.
    pub fn epoch(&self) -> Instant {
        self.epoch
    }

    /// How many backend errors were folded into an [`WatchError::EventsLost`]
    /// because too many were queued at once (they are counted, not dropped).
    pub fn collapsed_errors(&self) -> u64 {
        self.core.collapsed_errors
    }

    /// Wait up to `timeout` for debounced changes. Returns an empty list on a
    /// quiet timeout.
    ///
    /// Returns `Err` for a backend error ([`WatchError::Backend`]) or lost
    /// events ([`WatchError::EventsLost`]): call it again afterwards (the
    /// watcher keeps running) and re-read all saves. Pending errors are
    /// returned before any pending change.
    pub fn next_changes(&mut self, timeout: Duration) -> Result<Vec<SaveChange>, WatchError> {
        self.core.next_changes(timeout)
    }
}

/// Map an OS event to `(file name, change)` pairs for save files only.
fn classify(event: &Event) -> Vec<(String, ChangeKind)> {
    let change = match &event.kind {
        EventKind::Create(_) | EventKind::Modify(_) | EventKind::Any => ChangeKind::Written,
        // A finished write on Linux/inotify; plain opens and reads are ignored
        // so that our own reads (and other readers) do not look like changes.
        EventKind::Access(AccessKind::Close(AccessMode::Write)) => ChangeKind::Written,
        EventKind::Remove(_) => ChangeKind::Removed,
        EventKind::Access(_) | EventKind::Other => return Vec::new(),
    };
    event
        .paths
        .iter()
        .filter_map(|p| p.file_name()?.to_str())
        .filter(|name| crate::is_save_file_name(name))
        .map(|name| (name.to_owned(), change))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn a_burst_becomes_one_change_with_first_and_last_times() {
        let t0 = Instant::now();
        let mut d = Debouncer::new(ms(50));
        d.push("persist.raid.json", ChangeKind::Written, t0);
        d.push("persist.raid.json", ChangeKind::Written, t0 + ms(10));
        d.push("persist.raid.json", ChangeKind::Written, t0 + ms(30));
        assert!(
            d.poll(t0 + ms(60)).is_empty(),
            "still inside the quiet window"
        );
        let out = d.poll(t0 + ms(80));
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].file, "persist.raid.json");
        assert_eq!(out[0].kind, SaveKind::Raid);
        assert_eq!(out[0].first_event, t0);
        assert_eq!(out[0].last_event, t0 + ms(30));
        assert_eq!(out[0].raw_events, 3);
        assert!(d.is_idle());
    }

    #[test]
    fn files_are_debounced_independently_and_ordered_by_first_event() {
        let t0 = Instant::now();
        let mut d = Debouncer::new(ms(20));
        d.push("persist.roster.json", ChangeKind::Written, t0 + ms(5));
        d.push("persist.map.json", ChangeKind::Written, t0);
        d.push("persist.raid.json", ChangeKind::Written, t0 + ms(15));
        // map and roster are quiet at +25, raid is not yet (last +15 -> due +35).
        let first = d.poll(t0 + ms(25));
        let names: Vec<_> = first.iter().map(|c| c.file.as_str()).collect();
        assert_eq!(names, ["persist.map.json", "persist.roster.json"]);
        assert_eq!(d.next_deadline(), Some(t0 + ms(35)));
        assert_eq!(d.poll(t0 + ms(40)).len(), 1);
    }

    #[test]
    fn the_last_event_of_a_burst_decides_written_or_removed() {
        let t0 = Instant::now();
        let mut d = Debouncer::new(ms(10));
        d.push("persist.raid.json", ChangeKind::Written, t0);
        d.push("persist.raid.json", ChangeKind::Removed, t0 + ms(1));
        assert_eq!(d.poll(t0 + ms(20))[0].change, ChangeKind::Removed);
        d.push("persist.raid.json", ChangeKind::Removed, t0 + ms(30));
        d.push("persist.raid.json", ChangeKind::Written, t0 + ms(31));
        assert_eq!(d.poll(t0 + ms(50))[0].change, ChangeKind::Written);
    }

    #[test]
    fn a_later_burst_is_a_new_change() {
        let t0 = Instant::now();
        let mut d = Debouncer::new(ms(10));
        d.push("persist.game.json", ChangeKind::Written, t0);
        assert_eq!(d.poll(t0 + ms(20)).len(), 1);
        d.push("persist.game.json", ChangeKind::Written, t0 + ms(100));
        let out = d.poll(t0 + ms(120));
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].first_event, t0 + ms(100));
        assert_eq!(out[0].raw_events, 1);
    }

    #[test]
    fn offsets_are_relative_to_the_epoch() {
        let t0 = Instant::now();
        let change = SaveChange {
            file: "persist.raid.json".into(),
            kind: SaveKind::Raid,
            change: ChangeKind::Written,
            first_event: t0 + ms(250),
            last_event: t0 + ms(260),
            raw_events: 2,
        };
        assert_eq!(change.first_event_since(t0), ms(250));
        assert_eq!(change.first_event_since(t0 + ms(300)), Duration::ZERO);
    }

    #[test]
    fn only_save_files_and_real_changes_are_classified() {
        use notify::event::{CreateKind, ModifyKind, RemoveKind};
        let path = |n: &str| std::path::PathBuf::from("/x/profile_1").join(n);
        let ev = |kind, names: &[&str]| {
            let mut e = Event::new(kind);
            for n in names {
                e = e.add_path(path(n));
            }
            e
        };
        let got = classify(&ev(
            EventKind::Modify(ModifyKind::Any),
            &[
                "persist.raid.json",
                "novelty_tracker.json",
                "persist.raid.json.tmp",
            ],
        ));
        assert_eq!(got, [("persist.raid.json".to_owned(), ChangeKind::Written)]);
        assert_eq!(
            classify(&ev(
                EventKind::Create(CreateKind::File),
                &["persist.map.json"]
            )),
            [("persist.map.json".to_owned(), ChangeKind::Written)]
        );
        assert_eq!(
            classify(&ev(
                EventKind::Remove(RemoveKind::File),
                &["persist.map.json"]
            )),
            [("persist.map.json".to_owned(), ChangeKind::Removed)]
        );
        // Opening or reading a save is not a change.
        assert!(
            classify(&ev(
                EventKind::Access(AccessKind::Open(notify::event::AccessMode::Any)),
                &["persist.raid.json"]
            ))
            .is_empty()
        );
        assert!(
            classify(&ev(
                EventKind::Access(AccessKind::Close(AccessMode::Read)),
                &["persist.raid.json"]
            ))
            .is_empty()
        );
        // A finished write is.
        assert_eq!(
            classify(&ev(
                EventKind::Access(AccessKind::Close(AccessMode::Write)),
                &["persist.raid.json"]
            ))
            .len(),
            1
        );
    }

    fn core() -> (mpsc::Sender<RawMsg>, Core) {
        let (tx, rx) = mpsc::channel();
        (tx, Core::new(rx, ms(10)))
    }

    fn feed(tx: &mpsc::Sender<RawMsg>, res: notify::Result<Event>) {
        for m in translate(res, Instant::now()) {
            tx.send(m).unwrap();
        }
    }

    #[test]
    fn a_backend_error_is_reported_not_dropped() {
        let (tx, mut c) = core();
        feed(&tx, Err(notify::Error::generic("queue trouble")));
        match c.next_changes(ms(5)) {
            Err(WatchError::Backend(e)) => assert!(e.to_string().contains("queue trouble")),
            other => panic!("{other:?}"),
        }
        // Reported once; the watcher keeps working.
        assert!(c.next_changes(ms(5)).unwrap().is_empty());
        assert!(WatchError::Backend(notify::Error::generic("x")).requires_rescan());
    }

    #[test]
    fn a_rescan_notice_is_reported_as_lost_events() {
        use notify::event::Flag;
        let (tx, mut c) = core();
        // This is what inotify (IN_Q_OVERFLOW) and Windows (buffer overflow)
        // produce: an `Other` event with the rescan flag and no paths. The old
        // classifier dropped it as "not a change".
        feed(&tx, Ok(Event::new(EventKind::Other).set_flag(Flag::Rescan)));
        feed(&tx, Ok(Event::new(EventKind::Other).set_flag(Flag::Rescan)));
        assert!(matches!(c.next_changes(ms(5)), Err(WatchError::EventsLost)));
        // Two notices in a row are one report.
        assert!(c.next_changes(ms(5)).unwrap().is_empty());
        assert!(WatchError::EventsLost.requires_rescan());
        assert!(!WatchError::Disconnected.requires_rescan());
    }

    #[test]
    fn an_ordinary_other_event_without_the_flag_is_not_an_error() {
        let (tx, mut c) = core();
        feed(&tx, Ok(Event::new(EventKind::Other)));
        assert!(c.next_changes(ms(5)).unwrap().is_empty());
    }

    #[test]
    fn errors_come_first_and_already_seen_changes_are_kept() {
        let (tx, mut c) = core();
        let ev = Event::new(EventKind::Modify(notify::event::ModifyKind::Any))
            .add_path("/x/profile_1/persist.raid.json".into());
        feed(&tx, Ok(ev));
        feed(&tx, Err(notify::Error::generic("boom")));
        assert!(matches!(
            c.next_changes(ms(50)),
            Err(WatchError::Backend(_))
        ));
        let changes = c.next_changes(ms(100)).unwrap();
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].file, "persist.raid.json");
    }

    #[test]
    fn an_error_storm_is_collapsed_and_counted_never_silently_dropped() {
        let (tx, mut c) = core();
        for i in 0..(MAX_QUEUED_ERRORS + 10) {
            feed(&tx, Err(notify::Error::generic(&format!("e{i}"))));
        }
        let mut backend = 0;
        let mut lost = 0;
        loop {
            match c.next_changes(ms(2)) {
                Err(WatchError::Backend(_)) => backend += 1,
                Err(WatchError::EventsLost) => lost += 1,
                Ok(v) => {
                    assert!(v.is_empty());
                    break;
                }
                Err(e) => panic!("{e}"),
            }
        }
        assert_eq!(backend, MAX_QUEUED_ERRORS);
        assert_eq!(lost, 1, "the overflow is announced once");
        assert_eq!(c.collapsed_errors, 10);
    }

    #[test]
    fn a_stopped_backend_is_reported_after_pending_errors() {
        let (tx, mut c) = core();
        feed(&tx, Err(notify::Error::generic("last words")));
        drop(tx);
        assert!(matches!(c.next_changes(ms(5)), Err(WatchError::Backend(_))));
        assert!(matches!(
            c.next_changes(ms(5)),
            Err(WatchError::Disconnected)
        ));
    }
}
