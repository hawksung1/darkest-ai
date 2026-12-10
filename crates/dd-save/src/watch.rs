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

use std::collections::BTreeMap;
use std::fmt;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use notify::event::{AccessKind, AccessMode};
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};

use crate::folder::{SaveFolder, SaveKind};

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
    /// The event channel closed (the OS watcher stopped).
    Disconnected,
}

impl fmt::Display for WatchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WatchError::Notify(e) => write!(f, "cannot watch the save folder: {e}"),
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

struct RawEvent {
    at: Instant,
    file: String,
    change: ChangeKind,
}

/// Watches one save folder (non-recursively).
pub struct SaveWatcher {
    // Held to keep the OS watch alive.
    _watcher: RecommendedWatcher,
    rx: Receiver<RawEvent>,
    debouncer: Debouncer,
    epoch: Instant,
}

impl fmt::Debug for SaveWatcher {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SaveWatcher")
            .field("debouncer", &self.debouncer)
            .field("epoch", &self.epoch)
            .finish_non_exhaustive()
    }
}

impl SaveWatcher {
    /// Start watching `folder`.
    pub fn new(folder: &SaveFolder, debounce: Duration) -> Result<Self, WatchError> {
        let (tx, rx) = mpsc::channel();
        let mut watcher = notify::recommended_watcher(move |res: notify::Result<Event>| {
            // Stamp on arrival: this is the monotonic time we report.
            let at = Instant::now();
            let Ok(event) = res else { return };
            for (file, change) in classify(&event) {
                // The receiver may be gone during shutdown; that is fine.
                let _ = tx.send(RawEvent { at, file, change });
            }
        })?;
        watcher.watch(folder.path(), RecursiveMode::NonRecursive)?;
        Ok(SaveWatcher {
            _watcher: watcher,
            rx,
            debouncer: Debouncer::new(debounce),
            epoch: Instant::now(),
        })
    }

    /// The instant the watcher started; offsets in logs are relative to it.
    pub fn epoch(&self) -> Instant {
        self.epoch
    }

    /// Wait up to `timeout` for debounced changes. Returns an empty list on a
    /// quiet timeout.
    pub fn next_changes(&mut self, timeout: Duration) -> Result<Vec<SaveChange>, WatchError> {
        let give_up = Instant::now() + timeout;
        loop {
            let now = Instant::now();
            let ready = self.debouncer.poll(now);
            if !ready.is_empty() {
                return Ok(ready);
            }
            if now >= give_up {
                return Ok(ready);
            }
            // Sleep until the earlier of: end of timeout, next debounce deadline.
            let wake = self
                .debouncer
                .next_deadline()
                .map_or(give_up, |d| d.min(give_up));
            match self.rx.recv_timeout(wake.saturating_duration_since(now)) {
                Ok(raw) => self.absorb(raw),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Err(WatchError::Disconnected),
            }
            while let Ok(raw) = self.rx.try_recv() {
                self.absorb(raw);
            }
        }
    }

    fn absorb(&mut self, raw: RawEvent) {
        self.debouncer.push(&raw.file, raw.change, raw.at);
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
}
