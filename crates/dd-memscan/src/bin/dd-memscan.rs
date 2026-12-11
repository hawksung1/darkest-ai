//! `dd-memscan locate`: finds where the running game keeps the party's hit
//! points, by value scans against the spare slot's saves, and then measures
//! how much earlier memory shows an HP change than the save does.
//! Read-only (see the crate docs); `profile_0` is refused.
//!
//! `dd-memscan locate --save-dir <...\profile_1> [--exe Darkest.exe]
//!   [--cap-mb 1024] [--seconds 600] [--out locate.jsonl]`

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use dd_save::views::{BattleSnapshot, RaidView, RosterView};
use dd_save::{ProfileSelector, SaveFolder, SaveKind};

fn ms(t: SystemTime) -> u128 {
    t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis())
}

/// Hero (roster guid, hp) in party order, raid mtime, game build.
type SlotRead = (Vec<(i32, Option<f32>)>, Option<SystemTime>, Option<u16>);

/// Hero hp from the slot (party order) and the raid file's mtime.
fn read_slot(folder: &SaveFolder) -> Result<SlotRead, String> {
    let mtime = folder
        .list()
        .map_err(|e| format!("{e:?}"))?
        .into_iter()
        .find(|f| f.kind == SaveKind::Raid)
        .and_then(|f| f.modified);
    let raid = folder.load(&SaveKind::Raid).map_err(|e| format!("{e:?}"))?;
    let roster = folder
        .load(&SaveKind::Roster)
        .map_err(|e| format!("{e:?}"))?;
    let rv = RaidView::new(&raid).map_err(|e| format!("{e:?}"))?;
    let ro = RosterView::new(&roster).map_err(|e| format!("{e:?}"))?;
    let snap = BattleSnapshot::new(&rv, Some(&ro));
    Ok((
        snap.heroes.iter().map(|h| (h.guid, h.hp)).collect(),
        mtime,
        raid.build(),
    ))
}

fn main() -> ExitCode {
    let mut it = std::env::args().skip(1);
    if it.next().as_deref() != Some("locate") {
        eprintln!(
            "usage: dd-memscan locate --save-dir DIR [--exe Darkest.exe] [--cap-mb N] [--seconds N] [--out FILE]"
        );
        return ExitCode::from(2);
    }
    let (mut dir, mut exe, mut cap_mb, mut seconds, mut out) = (
        None,
        "Darkest.exe".to_owned(),
        1024usize,
        600u64,
        PathBuf::from("locate.jsonl"),
    );
    while let Some(a) = it.next() {
        let v = it.next();
        match (a.as_str(), v) {
            ("--save-dir", Some(v)) => dir = Some(PathBuf::from(v)),
            ("--exe", Some(v)) => exe = v,
            ("--cap-mb", Some(v)) => cap_mb = v.parse().unwrap_or(cap_mb),
            ("--seconds", Some(v)) => seconds = v.parse().unwrap_or(seconds),
            ("--out", Some(v)) => out = PathBuf::from(v),
            _ => {
                eprintln!("bad argument {a:?}");
                return ExitCode::from(2);
            }
        }
    }
    let Some(dir) = dir else {
        eprintln!("--save-dir is required");
        return ExitCode::from(2);
    };
    let folder = match SaveFolder::open(&dir, &ProfileSelector::new()) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("refused: {e:?}");
            return ExitCode::FAILURE;
        }
    };
    run(
        &folder,
        &exe,
        cap_mb << 20,
        Duration::from_secs(seconds),
        &out,
    )
}

#[cfg(not(any(windows, feature = "win32-typecheck")))]
fn run(_: &SaveFolder, _: &str, _: usize, _: Duration, _: &std::path::Path) -> ExitCode {
    let _ = (read_slot, ms, Instant::now);
    eprintln!("dd-memscan reads a Windows process; Windows only");
    ExitCode::FAILURE
}

#[cfg(any(windows, feature = "win32-typecheck"))]
fn run(
    folder: &SaveFolder,
    exe: &str,
    cap: usize,
    dur: Duration,
    out: &std::path::Path,
) -> ExitCode {
    use dd_memscan::win::{ReadOnlyProcess, find_process};
    use dd_memscan::{Pattern, scan_f32};
    use std::fs::OpenOptions;
    use std::io::Write;

    let mut log = match OpenOptions::new().create(true).append(true).open(out) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("log: {e}");
            return ExitCode::FAILURE;
        }
    };
    let mut emit = |line: String| {
        println!("{line}");
        let _ = writeln!(log, "{line}");
    };
    let Some(pid) = find_process(exe) else {
        eprintln!("{exe} is not running");
        return ExitCode::FAILURE;
    };
    let Some(proc_) = ReadOnlyProcess::open(pid) else {
        eprintln!("cannot open {exe} for reading");
        return ExitCode::FAILURE;
    };
    let (hp0, mtime, build) = match read_slot(folder) {
        Ok(x) => x,
        Err(e) => {
            eprintln!("slot: {e}");
            return ExitCode::FAILURE;
        }
    };
    // The running game must be the one writing this slot.
    match (proc_.start_time(), mtime) {
        (Some(st), Some(mt)) if mt >= st => {}
        _ => {
            eprintln!(
                "refused: the slot was not written since the game started (another slot in use?)"
            );
            return ExitCode::FAILURE;
        }
    }
    let t = Instant::now();
    let regions = proc_.snapshot(cap);
    let bytes: usize = regions.iter().map(|r| r.bytes.len()).sum();
    emit(format!(
        "{{\"kind\":\"snapshot\",\"build\":{},\"regions\":{},\"mb\":{},\"ms\":{}}}",
        build.map_or("null".into(), |b| b.to_string()),
        regions.len(),
        bytes >> 20,
        t.elapsed().as_millis()
    ));
    // Heroes are tracked by roster guid: party order changes (play-test:
    // the ranks were reshuffled between two saves).
    let guids: Vec<i32> = hp0.iter().map(|(g, _)| *g).collect();
    let mut cands: Vec<Vec<u64>> = hp0
        .iter()
        .map(|(_, h)| h.map_or_else(Vec::new, |v| scan_f32(&regions, v, 0.001)))
        .collect();
    emit(format!(
        "{{\"kind\":\"scan\",\"hp\":{:?},\"candidates\":{:?},\"ms\":{}}}",
        hp0.iter().map(|(_, h)| *h).collect::<Vec<_>>(),
        cands.iter().map(Vec::len).collect::<Vec<_>>(),
        t.elapsed().as_millis()
    ));
    let read = |a: u64| {
        proc_
            .read(a, 4)
            .and_then(|b| b.try_into().ok())
            .map(f32::from_le_bytes)
    };
    let by_guid = |hp: &[(i32, Option<f32>)], g: i32| -> Option<f32> {
        hp.iter().find(|(x, _)| *x == g).and_then(|(_, h)| *h)
    };
    let mut last_hp = hp0.clone();
    let mut last_mtime = mtime;
    // Last value seen in memory per hero and when it changed.
    let mut mem_seen: Vec<Option<(f32, SystemTime)>> = vec![None; hp0.len()];
    let start = Instant::now();
    while start.elapsed() < dur {
        // Memory side: the single remaining candidate per hero.
        for (i, c) in cands.iter().enumerate() {
            if c.len() == 1
                && let Some(v) = read(c[0])
                && mem_seen[i].is_none_or(|(old, _)| (old - v).abs() > 1e-3)
            {
                let now = SystemTime::now();
                if mem_seen[i].is_some() {
                    emit(format!(
                        "{{\"kind\":\"mem_change\",\"hero\":{i},\"hp\":{v},\"unix_ms\":{}}}",
                        ms(now)
                    ));
                }
                mem_seen[i] = Some((v, now));
            }
        }
        // Save side: narrow on every new write, and time the lag.
        let mt = folder
            .list()
            .ok()
            .and_then(|l| l.into_iter().find(|f| f.kind == SaveKind::Raid))
            .and_then(|f| f.modified);
        if mt != last_mtime {
            std::thread::sleep(Duration::from_millis(250));
            if let Ok((hp, mt2, _)) = read_slot(folder) {
                for (i, c) in cands.iter_mut().enumerate() {
                    let g = guids[i];
                    let (Some(v), Some(old)) = (by_guid(&hp, g), by_guid(&last_hp, g)) else {
                        continue;
                    };
                    if (v - old).abs() > 1e-3 {
                        let before = c.len();
                        c.retain(|&a| read(a).is_some_and(|x| (x - v).abs() <= 0.001));
                        emit(format!(
                            "{{\"kind\":\"narrow\",\"hero\":{i},\"hp\":{v},\"from\":{before},\"to\":{}}}",
                            c.len()
                        ));
                        if c.len() == 1 {
                            let pat = Pattern::around(&regions, c[0], 16, 16)
                                .map(|p| p.0.iter().filter(|b| b.is_some()).count());
                            emit(format!(
                                "{{\"kind\":\"located\",\"hero\":{i},\"addr\":\"{:#x}\",\"signature_fixed_bytes\":{}}}",
                                c[0],
                                pat.map_or("null".into(), |n| n.to_string())
                            ));
                        }
                    }
                    // Lag: memory showed this value before the save did.
                    if let (Some((mv, mt_mem)), Some(save_t)) = (mem_seen[i], mt2)
                        && (mv - v).abs() <= 1e-3
                        && (v - old).abs() > 1e-3
                    {
                        let lag = save_t.duration_since(mt_mem).map_or(
                            -(mt_mem.duration_since(save_t).map_or(0, |d| d.as_millis()) as i128),
                            |d| d.as_millis() as i128,
                        );
                        emit(format!(
                            "{{\"kind\":\"lag\",\"hero\":{i},\"memory_before_save_ms\":{lag}}}"
                        ));
                    }
                }
                last_hp = hp;
                last_mtime = mt2;
            } else {
                last_mtime = mt;
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    ExitCode::SUCCESS
}
