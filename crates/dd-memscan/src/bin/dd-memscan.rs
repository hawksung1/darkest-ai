//! `dd-memscan locate`: finds where the running game keeps the party's hit
//! points, by value scans against a spare slot's saves, and measures how
//! much earlier memory shows an HP change than the save does.
//!
//! Read-only (see the crate docs). The process is never named by the user:
//! it is the one process whose image path is DD1's executable inside the
//! Steam install found by detection (review 2026-12-12 B-2). The slot must
//! be a spare `profile_N` of the detected account (never `profile_0`), and
//! the log must not go into the save or game folders (M-5).
//!
//! `dd-memscan locate --save-dir <...\profile_1> [--cap-mb 512]
//!   [--seconds 600] [--out <file outside the save/game folders>]`

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use dd_save::steam::{SteamConfig, detect_system};
use dd_save::views::{BattleSnapshot, RaidView, RosterView};
use dd_save::{ProfileSelector, SaveFolder, SaveKind};

fn ms(t: SystemTime) -> u128 {
    t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis())
}

/// Hero (roster guid, hp) in party order, raid mtime, game build.
type SlotRead = (Vec<(i32, Option<f32>)>, Option<SystemTime>, Option<u16>);

/// Hero hp from the slot.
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

fn canon(p: &Path) -> String {
    dd_save::steam::canonical_text(p)
}

/// The default log: `logs/locate.jsonl` next to the executable.
fn default_out() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(|d| d.join("logs").join("locate.jsonl")))
        .unwrap_or_else(|| PathBuf::from("logs").join("locate.jsonl"))
}

fn main() -> ExitCode {
    let mut it = std::env::args().skip(1);
    if it.next().as_deref() != Some("locate") {
        eprintln!(
            "usage: dd-memscan locate --save-dir DIR [--cap-mb N] [--seconds N] [--out FILE] [--use-locator yes]"
        );
        return ExitCode::from(2);
    }
    let (mut dir, mut cap_mb, mut seconds, mut out) = (None, 512usize, 600u64, default_out());
    let mut use_locator = false;
    while let Some(a) = it.next() {
        let v = it.next();
        match (a.as_str(), v) {
            ("--save-dir", Some(v)) => dir = Some(PathBuf::from(v)),
            ("--cap-mb", Some(v)) => cap_mb = v.parse().unwrap_or(cap_mb).clamp(16, 4096),
            ("--seconds", Some(v)) => seconds = v.parse().unwrap_or(seconds),
            ("--out", Some(v)) => out = PathBuf::from(v),
            ("--use-locator", Some(v)) => use_locator = v == "yes",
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
    // Steam detection: the game install and the account's save folders.
    let det = detect_system(&SteamConfig::default());
    let Some(game_dir) = det.game_dir.clone() else {
        eprintln!("refused: the Darkest Dungeon install was not found by Steam detection");
        return ExitCode::FAILURE;
    };
    let remotes: Vec<String> = det
        .accounts
        .iter()
        .filter_map(|a| a.remote_dir.as_deref().map(canon))
        .collect();
    let in_account = remotes
        .iter()
        .any(|r| dd_memscan::inside_any(&canon(&dir), std::slice::from_ref(r)));
    if !in_account {
        eprintln!("refused: --save-dir is not a profile folder of the detected Steam account");
        return ExitCode::FAILURE;
    }
    if dd_save::steam::has_parent_dir(&out) || dd_save::steam::has_parent_dir(&dir) {
        eprintln!("refused: paths must not contain '..'");
        return ExitCode::FAILURE;
    }
    let mut forbidden = remotes.clone();
    forbidden.push(canon(&game_dir));
    let o = canon(&out);
    if dd_memscan::inside_any(&o, &forbidden) || o.to_ascii_lowercase().contains("262060") {
        eprintln!("refused: --out must not be inside the save or game folders");
        return ExitCode::FAILURE;
    }
    let folder = match SaveFolder::open(&dir, &ProfileSelector::new()) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("refused: {e:?}");
            return ExitCode::FAILURE;
        }
    };
    let cap = cap_mb.checked_shl(20).unwrap_or(512 << 20);
    run(
        &folder,
        &game_dir.to_string_lossy(),
        cap,
        Duration::from_secs(seconds),
        &out,
        use_locator,
    )
}

/// Pattern as text: hex bytes, `??` for wildcards.
fn pattern_text(p: &dd_memscan::Pattern) -> String {
    p.0.iter()
        .map(|b| b.map_or("??".to_owned(), |v| format!("{v:02X}")))
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(not(any(windows, feature = "win32-typecheck")))]
fn run(_: &SaveFolder, _: &str, _: usize, _: Duration, _: &Path, _: bool) -> ExitCode {
    let _ = (read_slot, ms, Instant::now, pattern_text);
    eprintln!("dd-memscan reads a Windows process; Windows only");
    ExitCode::FAILURE
}

#[cfg(any(windows, feature = "win32-typecheck"))]
fn run(
    folder: &SaveFolder,
    game_dir: &str,
    cap: usize,
    dur: Duration,
    out: &Path,
    use_locator: bool,
) -> ExitCode {
    use dd_memscan::Pattern;
    use dd_memscan::win::find_dd1;
    use std::fs::OpenOptions;
    use std::io::Write;

    if let Some(p) = out.parent() {
        let _ = std::fs::create_dir_all(p);
    }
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
    let proc_ = match find_dd1(game_dir) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("refused: no single DD1 process at the install path ({e:?})");
            return ExitCode::FAILURE;
        }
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
    let values: Vec<Option<f32>> = hp0.iter().map(|(_, h)| *h).collect();
    // Targeted re-find: signatures stored by an earlier run (locator.jsonl
    // next to the log, local only) are searched first; a hero whose
    // signature hits exactly once, at an address holding its save hp, is
    // located without a value scan.
    let locator_path = out.with_file_name("locator.jsonl");
    let mut pre: Vec<Option<Vec<u64>>> = vec![None; hp0.len()];
    if use_locator && let Ok(text) = std::fs::read_to_string(&locator_path) {
        // Latest signature per hero of this game build only, all searched
        // in one heap walk, at most 20 s in total.
        let sigs = dd_memscan::latest_signatures(&text, build);
        let pats: Vec<Pattern> = sigs.iter().map(|s| s.pattern.clone()).collect();
        let t1 = Instant::now();
        let (hits, scanned) = if pats.is_empty() {
            (Vec::new(), 0)
        } else {
            proc_.find_patterns_streaming(&pats, cap, Duration::from_secs(20))
        };
        for (sig, hits) in sigs.iter().zip(&hits) {
            let Some(i) = hp0.iter().position(|(g, _)| *g == sig.hero_guid) else {
                continue;
            };
            // One hit, or up to MAX_AGREEING_COPIES hits that all hold the
            // save's hp (copies of one value, see `agreed_value`).
            let addrs: Vec<u64> = hits.iter().map(|h| h + 16).collect();
            let readings: Vec<Option<f32>> = addrs
                .iter()
                .map(|&a| {
                    proc_
                        .read(a, 4)
                        .and_then(|b| b.try_into().ok())
                        .map(f32::from_le_bytes)
                })
                .collect();
            // All hits must hold the save's hp now (agreement only; trust
            // comes later, see `HeroTrack::refound`).
            let ok = dd_memscan::agreed_after(&readings, 0, 0, 0.001)
                .zip(values[i])
                .is_some_and(|(m, s)| (m - s).abs() <= 0.001);
            emit(format!(
                "{{\"kind\":\"refind\",\"hero_guid\":{},\"hits\":{},\"matches_save\":{ok}}}",
                sig.hero_guid,
                hits.len()
            ));
            if ok {
                pre[i] = Some(addrs.clone());
            }
        }
        emit(format!(
            "{{\"kind\":\"refind_walk\",\"patterns\":{},\"mb\":{},\"ms\":{}}}",
            pats.len(),
            scanned >> 20,
            t1.elapsed().as_millis()
        ));
    }
    let need: Vec<Option<f32>> = values
        .iter()
        .zip(&pre)
        .map(|(v, p)| if p.is_some() { None } else { *v })
        .collect();
    let (mut cands, scanned) = if need.iter().any(Option::is_some) {
        proc_.scan_f32_streaming(&need, 0.001, cap, 2 << 20, Duration::from_secs(60))
    } else {
        (vec![Vec::new(); need.len()], 0)
    };
    for (i, p) in pre.iter().enumerate() {
        if let Some(a) = p {
            cands[i] = a.clone();
        }
    }
    emit(format!(
        "{{\"kind\":\"scan\",\"build\":{},\"mb\":{},\"hp\":{:?},\"candidates\":{:?},\"ms\":{}}}",
        build.map_or("null".into(), |b| b.to_string()),
        scanned >> 20,
        values,
        cands.iter().map(Vec::len).collect::<Vec<_>>(),
        t.elapsed().as_millis()
    ));
    // Heroes are tracked by roster guid: the party order changes.
    let guids: Vec<i32> = hp0.iter().map(|(g, _)| *g).collect();
    let by_guid = |hp: &[(i32, Option<f32>)], g: i32| -> Option<f32> {
        hp.iter().find(|(x, _)| *x == g).and_then(|(_, h)| *h)
    };
    let read = |a: u64| {
        proc_
            .read(a, 4)
            .and_then(|b| b.try_into().ok())
            .map(f32::from_le_bytes)
    };
    let mut last_hp = hp0.clone();
    let mut last_mtime = mtime;
    let mut mem_seen: Vec<Option<(f32, SystemTime)>> = vec![None; hp0.len()];
    // Trust per hero (one address, or agreeing copies), see `HeroTrack`.
    let mut track: Vec<dd_memscan::HeroTrack> = pre
        .iter()
        .map(|p| match p {
            Some(a) => dd_memscan::HeroTrack::refound(a.len()),
            None => dd_memscan::HeroTrack::scanned(),
        })
        .collect();
    let start = Instant::now();
    let mut last_save_poll = Instant::now();
    let mut last_rescan: Option<Instant> = None;
    while start.elapsed() < dur {
        if proc_.exited() {
            emit("{\"kind\":\"game_exited\"}".into());
            break;
        }
        for (i, c) in cands.iter().enumerate() {
            if !track[i].located {
                continue;
            }
            let readings: Vec<Option<f32>> = c.iter().map(|&a| read(a)).collect();
            let v = track[i].read(&readings, 1e-3);
            if v.is_none() {
                emit(format!(
                    "{{\"kind\":\"unlocated\",\"hero_guid\":{},\"copies\":{}}}",
                    guids[i],
                    c.len()
                ));
                mem_seen[i] = None;
            }
            if let Some(v) = v
                && mem_seen[i].is_none_or(|(old, _)| (old - v).abs() > 1e-3)
            {
                let now = SystemTime::now();
                if mem_seen[i].is_some() {
                    emit(format!(
                        "{{\"kind\":\"mem_change\",\"hero_guid\":{},\"hp\":{v},\"unix_ms\":{}}}",
                        guids[i],
                        ms(now)
                    ));
                }
                mem_seen[i] = Some((v, now));
            }
        }
        // Save side every 200 ms (saves come every few seconds).
        if last_save_poll.elapsed() >= Duration::from_millis(200) {
            last_save_poll = Instant::now();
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
                        if (v - old).abs() > 1e-3 && !track[i].located && !c.is_empty() {
                            let before = c.len();
                            c.retain(|&a| read(a).is_some_and(|x| (x - v).abs() <= 0.001));
                            let readings: Vec<Option<f32>> = c.iter().map(|&a| read(a)).collect();
                            let now_located = track[i].on_hp_change(&readings, 1e-3);
                            emit(format!(
                                "{{\"kind\":\"narrow\",\"hero_guid\":{g},\"hp\":{v},\"from\":{before},\"to\":{}}}",
                                c.len()
                            ));
                            if now_located {
                                let region = proc_.around(c[0], 64, 64);
                                let sig = region
                                    .as_ref()
                                    .and_then(|r| Pattern::around(r, c[0], 16, 16));
                                // Neighbourhood as floats (offset: value) to
                                // find max hp, stress, rank next to hp.
                                let near: Vec<String> = region
                                    .as_ref()
                                    .map(|r| {
                                        (0..33)
                                            .filter_map(|k| {
                                                let off = k * 4;
                                                let b: [u8; 4] = r[0]
                                                    .bytes
                                                    .get(off..off + 4)?
                                                    .try_into()
                                                    .ok()?;
                                                let v = f32::from_le_bytes(b);
                                                (v.is_finite() && v.abs() < 1.0e6 && v != 0.0)
                                                    .then(|| format!("\"{}\":{v}", off as i64 - 64))
                                            })
                                            .collect()
                                    })
                                    .unwrap_or_default();
                                emit(format!(
                                    "{{\"kind\":\"located\",\"hero_guid\":{g},\"copies\":{},\"narrows\":{},\"near_f32\":{{{}}}}}",
                                    c.len(),
                                    track[i].narrows,
                                    near.join(",")
                                ));
                                if let Some(p) = sig {
                                    let line = format!(
                                        "{{\"hero_guid\":{g},\"build\":{},\"pattern\":\"{}\"}}",
                                        build.map_or("null".into(), |b| b.to_string()),
                                        pattern_text(&p)
                                    );
                                    if let Ok(mut f) = OpenOptions::new()
                                        .create(true)
                                        .append(true)
                                        .open(&locator_path)
                                    {
                                        let _ = writeln!(f, "{line}");
                                    }
                                }
                            }
                        }
                        if let (Some((mv, mt_mem)), Some(save_t)) = (mem_seen[i], mt2)
                            && (mv - v).abs() <= 1e-3
                            && (v - old).abs() > 1e-3
                        {
                            let lag = match save_t.duration_since(mt_mem) {
                                Ok(d) => d.as_millis() as i128,
                                Err(e) => -(e.duration().as_millis() as i128),
                            };
                            emit(format!(
                                "{{\"kind\":\"lag\",\"hero_guid\":{g},\"memory_before_save_ms\":{lag}}}"
                            ));
                        }
                    }
                    // Heroes whose candidates were all dropped (the value
                    // moved, or every copy disagreed) are scanned again for
                    // their current save hp, at most once a minute
                    // (review of PR #14).
                    let lost: Vec<usize> = (0..cands.len())
                        .filter(|&i| cands[i].is_empty() && by_guid(&hp, guids[i]).is_some())
                        .collect();
                    if !lost.is_empty()
                        && last_rescan
                            .is_none_or(|t: Instant| t.elapsed() >= Duration::from_secs(60))
                    {
                        let need: Vec<Option<f32>> = (0..cands.len())
                            .map(|i| lost.contains(&i).then(|| by_guid(&hp, guids[i])).flatten())
                            .collect();
                        let t1 = Instant::now();
                        let (found, scanned) = proc_.scan_f32_streaming(
                            &need,
                            0.001,
                            cap,
                            2 << 20,
                            Duration::from_secs(60),
                        );
                        // The minute counts from the END of the scan (a scan
                        // can take up to 60 s itself; review of PR #18).
                        last_rescan = Some(Instant::now());
                        for &i in &lost {
                            cands[i] = found[i].clone();
                            track[i] = dd_memscan::HeroTrack::scanned();
                            mem_seen[i] = None;
                        }
                        emit(format!(
                            "{{\"kind\":\"rescan\",\"heroes\":{:?},\"candidates\":{:?},\"mb\":{},\"ms\":{}}}",
                            lost.iter().map(|&i| guids[i]).collect::<Vec<_>>(),
                            lost.iter().map(|&i| cands[i].len()).collect::<Vec<_>>(),
                            scanned >> 20,
                            t1.elapsed().as_millis()
                        ));
                    }
                    last_hp = hp;
                    last_mtime = mt2;
                } else {
                    last_mtime = mt;
                }
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    ExitCode::SUCCESS
}
