//! Calibration of the screen probes from screenshots (PC procedure:
//! `docs/playtest/screen-calibration.md`).
//!
//! Three steps, all offline and read-only (they read PNG files the CEO
//! saved, nothing else; no input, no game access):
//!
//! 1. `extract`: one screenshot plus its screen label -> a capture file
//!    holding, at fixed normalized positions (the registry anchors and a
//!    32x18 grid), the mean colour of a small patch.
//! 2. `build`: several captures (at least [`MIN_CAPTURES`] independent ones
//!    per label, plus captures of other screens to separate from) -> the
//!    probes file: per label the points that are stable across its own
//!    captures and different from every other capture, with colour ranges.
//!    A label without enough such points stays `unmeasured` (it will never
//!    be recognised; rule 3).
//! 3. `read`: runs the reader and the probes on screenshots.
//!
//! Capture and probes files are written only under a directory named
//! `logs` (gitignored). They hold colours of the game's screens, so they
//! are local evidence and never committed.

use super::{
    ColorRange, LabelProbes, Match, Probe, ProbeTable, ScreenLabel, combine, is_16x9, match_by,
    match_frame, patch_mean,
};
use crate::screen::{self, Frame, PixelOrder};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};
use std::process::ExitCode;

pub const GRID_COLS: u32 = 32;
pub const GRID_ROWS: u32 = 18;
pub const CAPTURE_FORMAT: &str = "dd-screen-capture/1";
pub const PROBES_FORMAT: &str = "dd-screen-probes/1";
/// Independent captures (different runs) a label needs.
pub const MIN_CAPTURES: usize = 2;
/// Widest spread (per channel) of a probe's colour over a label's captures.
pub const MAX_SPREAD: i32 = 14;
/// Safety pad added to each side of a measured range.
pub const PAD: i32 = 10;
/// Smallest gap (after padding) in at least one channel between a probe's
/// range and every other capture's range at the same point.
pub const MIN_SEP: i32 = 6;
/// Most probes kept per label.
pub const MAX_PROBES: usize = 16;
/// Screens that cannot be recognised by probes (the HP-bar reader or nobody
/// reads them) but whose captures are used to keep probes from matching them.
pub const REFERENCE_LABELS: &[&str] = &["combat", "dungeon_explore", "popup", "loading"];

/// A label accepted in a capture: a probe label or a reference screen.
pub fn valid_capture_label(s: &str) -> bool {
    ScreenLabel::parse(s).is_some() || REFERENCE_LABELS.contains(&s)
}

#[derive(Debug, Clone, PartialEq)]
pub struct CapturePoint {
    pub name: String,
    pub x: f32,
    pub y: f32,
    pub mean: [u8; 3],
}

#[derive(Debug, Clone, PartialEq)]
pub struct Capture {
    pub label: String,
    pub points: Vec<CapturePoint>,
}

impl Capture {
    fn get(&self, name: &str) -> Option<[u8; 3]> {
        self.points.iter().find(|p| p.name == name).map(|p| p.mean)
    }
}

/// The candidate positions: registry anchors then the grid cell centres.
fn candidate_positions() -> Vec<(String, f32, f32)> {
    let mut out: Vec<(String, f32, f32)> = dd_ui::clickables::all()
        .into_iter()
        .map(|k| {
            (
                format!("anchor:{}", k.name),
                k.cx / super::REF_W,
                k.cy / super::REF_H,
            )
        })
        .collect();
    for gy in 0..GRID_ROWS {
        for gx in 0..GRID_COLS {
            out.push((
                format!("g{gx:02}_{gy:02}"),
                (gx as f32 + 0.5) / GRID_COLS as f32,
                (gy as f32 + 0.5) / GRID_ROWS as f32,
            ));
        }
    }
    out
}

/// Samples a frame at the candidate positions.
pub fn extract(f: &Frame, label: &str) -> Result<Capture, String> {
    if !valid_capture_label(label) {
        return Err(format!(
            "unknown label {label:?} (see `screen-calib labels`)"
        ));
    }
    if !is_16x9(f) {
        return Err("the screenshot must be 16:9 (the game client area, 1280x720)".into());
    }
    if f.width < 640 {
        return Err("the screenshot is smaller than 640 px wide".into());
    }
    let mut points = Vec::new();
    for (name, x, y) in candidate_positions() {
        let mean = patch_mean(f, x, y).ok_or("a probe position lies outside the frame")?;
        points.push(CapturePoint { name, x, y, mean });
    }
    Ok(Capture {
        label: label.to_string(),
        points,
    })
}

pub fn capture_to_json(c: &Capture) -> Value {
    json!({
        "format": CAPTURE_FORMAT,
        "label": c.label,
        "grid": { "cols": GRID_COLS, "rows": GRID_ROWS },
        "points": c.points.iter()
            .map(|p| json!({"name": p.name, "x": p.x, "y": p.y, "mean": p.mean}))
            .collect::<Vec<_>>(),
    })
}

fn rgb_of(v: &Value) -> Option<[u8; 3]> {
    let a = v.as_array()?;
    if a.len() != 3 {
        return None;
    }
    let mut out = [0u8; 3];
    for (i, x) in a.iter().enumerate() {
        out[i] = u8::try_from(x.as_u64()?).ok()?;
    }
    Some(out)
}

pub fn capture_from_json(text: &str) -> Result<Capture, String> {
    let v: Value = serde_json::from_str(text).map_err(|e| format!("not JSON: {e}"))?;
    if v["format"] != CAPTURE_FORMAT {
        return Err(format!("not a {CAPTURE_FORMAT} file"));
    }
    let label = v["label"].as_str().ok_or("missing label")?.to_string();
    if !valid_capture_label(&label) {
        return Err(format!("unknown label {label:?}"));
    }
    let mut points = Vec::new();
    for p in v["points"].as_array().ok_or("missing points")? {
        points.push(CapturePoint {
            name: p["name"].as_str().ok_or("point without name")?.to_string(),
            x: p["x"].as_f64().ok_or("point without x")? as f32,
            y: p["y"].as_f64().ok_or("point without y")? as f32,
            mean: rgb_of(&p["mean"]).ok_or("bad mean")?,
        });
    }
    Ok(Capture { label, points })
}

/// What `build` decided for one label.
#[derive(Debug, Clone, PartialEq)]
pub struct LabelReport {
    pub label: ScreenLabel,
    pub captures: usize,
    pub probes: usize,
    /// Why the label stayed unmeasured; `None` when measured.
    pub reason: Option<String>,
}

/// A capture checked against the table that was just built.
#[derive(Debug, Clone, PartialEq)]
pub struct SelfCheck {
    pub label: String,
    pub got: Match,
    pub ok: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Built {
    pub table: ProbeTable,
    pub reports: Vec<LabelReport>,
    pub selfcheck: Vec<SelfCheck>,
}

type Span = ([i32; 3], [i32; 3]);

fn spans(caps: &[&Capture]) -> BTreeMap<String, (f32, f32, Span)> {
    let mut out: BTreeMap<String, (f32, f32, Span, usize)> = BTreeMap::new();
    for c in caps {
        for p in &c.points {
            let m = p.mean.map(i32::from);
            out.entry(p.name.clone())
                .and_modify(|e| {
                    for (i, v) in m.iter().enumerate() {
                        e.2.0[i] = e.2.0[i].min(*v);
                        e.2.1[i] = e.2.1[i].max(*v);
                    }
                    e.3 += 1;
                })
                .or_insert((p.x, p.y, (m, m), 1));
        }
    }
    out.into_iter()
        .filter(|(_, e)| e.3 == caps.len())
        .map(|(k, e)| (k, (e.0, e.1, e.2)))
        .collect()
}

/// Gap between two ranges once both are padded: positive in the channel
/// where they are disjoint, the largest such gap over channels.
fn separation(a: &Span, b: &Span) -> i32 {
    (0..3)
        .map(|i| {
            let (alo, ahi) = (a.0[i] - PAD, a.1[i] + PAD);
            let (blo, bhi) = (b.0[i] - PAD, b.1[i] + PAD);
            (blo - ahi).max(alo - bhi)
        })
        .max()
        .unwrap_or(i32::MIN)
}

/// Builds the probes from captures. Pure.
pub fn build(captures: &[Capture]) -> Built {
    let mut groups: BTreeMap<&str, Vec<&Capture>> = BTreeMap::new();
    for c in captures {
        groups.entry(c.label.as_str()).or_default().push(c);
    }
    let span_of: BTreeMap<&str, BTreeMap<String, (f32, f32, Span)>> =
        groups.iter().map(|(l, caps)| (*l, spans(caps))).collect();
    let mut table = ProbeTable::unmeasured();
    let mut reports = Vec::new();
    for &label in ScreenLabel::ALL {
        let n = groups.get(label.name()).map_or(0, Vec::len);
        let mut reason = None;
        let mut chosen: Vec<(i32, i32, String, f32, f32, Span)> = Vec::new();
        if n < MIN_CAPTURES {
            reason = Some(format!("{n} captures, need {MIN_CAPTURES}"));
        } else if groups.keys().all(|k| *k == label.name()) {
            reason = Some("no other screen captured to separate from".into());
        } else {
            for (name, (x, y, sp)) in &span_of[label.name()] {
                let spread = (0..3).map(|i| sp.1[i] - sp.0[i]).max().unwrap_or(0);
                if spread > MAX_SPREAD {
                    continue;
                }
                let sep = span_of
                    .iter()
                    .filter(|(l, _)| **l != label.name())
                    .filter_map(|(_, m)| m.get(name).map(|(_, _, o)| separation(sp, o)))
                    .min()
                    .unwrap_or(i32::MIN);
                if sep >= MIN_SEP {
                    chosen.push((sep, spread, name.clone(), *x, *y, *sp));
                }
            }
            // Most separated first, then the steadiest, then by name.
            chosen.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
            chosen.truncate(MAX_PROBES);
            if chosen.len() < super::MIN_PROBES {
                reason = Some(format!(
                    "{} separable probes, need {}",
                    chosen.len(),
                    super::MIN_PROBES
                ));
            }
        }
        let probes = if reason.is_none() { chosen.len() } else { 0 };
        if reason.is_none() {
            let entry = LabelProbes {
                label,
                probes: chosen
                    .iter()
                    .map(|(_, _, name, x, y, sp)| Probe {
                        name: name.clone(),
                        x: *x,
                        y: *y,
                        range: Some(ColorRange {
                            lo: sp.0.map(|v| (v - PAD).clamp(0, 255) as u8),
                            hi: sp.1.map(|v| (v + PAD).clamp(0, 255) as u8),
                        }),
                    })
                    .collect(),
            };
            if let Some(slot) = table.labels.iter_mut().find(|l| l.label == label) {
                *slot = entry;
            }
        }
        reports.push(LabelReport {
            label,
            captures: n,
            probes,
            reason,
        });
    }
    let measured: Vec<ScreenLabel> = table.recognisable();
    let selfcheck = captures
        .iter()
        .map(|c| {
            let got = match_by(&table, |p| c.get(&p.name));
            let want = ScreenLabel::parse(&c.label).filter(|l| measured.contains(l));
            let ok = match (want, got) {
                (Some(w), Match::One(g)) => w == g,
                (None, Match::None) => true,
                _ => false,
            };
            SelfCheck {
                label: c.label.clone(),
                got,
                ok,
            }
        })
        .collect();
    Built {
        table,
        reports,
        selfcheck,
    }
}

/// The probes file. Unmeasured labels are listed with their reason.
pub fn table_to_json(table: &ProbeTable, reports: &[LabelReport]) -> Value {
    let mut labels = serde_json::Map::new();
    for l in &table.labels {
        let rep = reports.iter().find(|r| r.label == l.label);
        let v = if l.recognisable() {
            json!({
                "status": "measured",
                "captures": rep.map_or(0, |r| r.captures),
                "probes": l.probes.iter().filter_map(|p| p.range.map(|r| json!({
                    "name": p.name, "x": p.x, "y": p.y, "lo": r.lo, "hi": r.hi,
                }))).collect::<Vec<_>>(),
            })
        } else {
            json!({
                "status": "unmeasured",
                "reason": rep.and_then(|r| r.reason.clone()).unwrap_or_else(|| "not captured".into()),
                "captures": rep.map_or(0, |r| r.captures),
                "probes": [],
            })
        };
        labels.insert(l.label.name().to_string(), v);
    }
    json!({ "format": PROBES_FORMAT, "labels": labels })
}

/// Loads a probes file. Labels absent from the file, or marked
/// `unmeasured`, keep the committed default (unmeasured). A probe with a
/// null range is unmeasured too, which makes its label unrecognisable.
pub fn table_from_json(text: &str) -> Result<ProbeTable, String> {
    let v: Value = serde_json::from_str(text).map_err(|e| format!("not JSON: {e}"))?;
    if v["format"] != PROBES_FORMAT {
        return Err(format!("not a {PROBES_FORMAT} file"));
    }
    let mut table = ProbeTable::unmeasured();
    for (name, entry) in v["labels"].as_object().ok_or("missing labels")? {
        let label = ScreenLabel::parse(name).ok_or(format!("unknown label {name:?}"))?;
        match entry["status"].as_str() {
            Some("unmeasured") => continue,
            Some("measured") => {}
            _ => return Err(format!("{name}: status must be measured or unmeasured")),
        }
        let mut probes = Vec::new();
        for p in entry["probes"]
            .as_array()
            .ok_or(format!("{name}: no probes"))?
        {
            let unit = |k: &str| {
                p[k].as_f64()
                    .map(|f| f as f32)
                    .filter(|f| (0.0..=1.0).contains(f))
                    .ok_or(format!("{name}: probe {k} not in 0..1"))
            };
            let range = if p["lo"].is_null() && p["hi"].is_null() {
                None
            } else {
                let (lo, hi) = (
                    rgb_of(&p["lo"]).ok_or(format!("{name}: bad lo"))?,
                    rgb_of(&p["hi"]).ok_or(format!("{name}: bad hi"))?,
                );
                if (0..3).any(|i| lo[i] > hi[i]) {
                    return Err(format!("{name}: lo above hi"));
                }
                Some(ColorRange { lo, hi })
            };
            probes.push(Probe {
                name: p["name"].as_str().unwrap_or("").to_string(),
                x: unit("x")?,
                y: unit("y")?,
                range,
            });
        }
        if let Some(slot) = table.labels.iter_mut().find(|l| l.label == label) {
            *slot = LabelProbes { label, probes };
        }
    }
    Ok(table)
}

/// Loads a probes file from disk.
pub fn load_table(path: &Path) -> Result<ProbeTable, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    table_from_json(&text).map_err(|e| format!("{}: {e}", path.display()))
}

/// Output files are written only below a directory named `logs`
/// (gitignored), never through `..`.
pub fn is_local_logs_path(p: &Path) -> bool {
    let mut has_logs = false;
    for c in p.components() {
        match c {
            Component::ParentDir => return false,
            Component::Normal(n) if n == "logs" => has_logs = true,
            _ => {}
        }
    }
    has_logs
}

fn write_local(path: &Path, v: &Value) -> Result<(), String> {
    if !is_local_logs_path(path) {
        return Err(format!(
            "{}: output must be under a `logs` directory (gitignored); screen colours are never committed",
            path.display()
        ));
    }
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let text = serde_json::to_string_pretty(v).map_err(|e| e.to_string())?;
    std::fs::write(path, text + "\n").map_err(|e| format!("{}: {e}", path.display()))
}

/// Decoded screenshot, RGBA, opaque.
struct Shot {
    w: u32,
    h: u32,
    rgba: Vec<u8>,
}

impl Shot {
    fn frame(&self) -> Frame<'_> {
        Frame {
            width: self.w,
            height: self.h,
            order: PixelOrder::Rgba,
            pixels: &self.rgba,
        }
    }
}

fn load_png(path: &Path) -> Result<Shot, String> {
    // The slot of the user's real campaign is never touched, not even as a
    // screenshot name (rule 1).
    let shown = path.to_string_lossy().to_lowercase();
    if shown.contains("profile_0") {
        return Err(format!("{}: refused (profile_0)", path.display()));
    }
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let pm = dd_ui::Pixmap::decode_png(&bytes)
        .map_err(|_| format!("{}: not a readable PNG", path.display()))?;
    let rgba = pm.data().to_vec();
    if rgba.as_chunks::<4>().0.iter().any(|p| p[3] != 255) {
        return Err(format!(
            "{}: has transparent pixels; save an opaque screenshot of the client area",
            path.display()
        ));
    }
    Ok(Shot {
        w: pm.width(),
        h: pm.height(),
        rgba,
    })
}

pub const USAGE: &str = "dd-advisor screen-calib: calibrate the screen probes (read-only, offline)
  screen-calib labels
      list the screen labels and the reference labels
  screen-calib extract --shot FILE.png --label NAME [--out logs/screen-calib/NAME-STEM.json]
      sample a screenshot (16:9, the game client area) at the probe positions
  screen-calib build [--out logs/screen-calib/probes.local.json] CAPTURE.json...
      choose probes from captures (>= 2 per label, plus other screens)
  screen-calib read --probes FILE.json FILE.png...
      run the reader and the probes on screenshots
Outputs are written only below a directory named `logs` (gitignored).
Procedure: docs/playtest/screen-calibration.md";

fn fail(msg: &str) -> ExitCode {
    eprintln!("error: {msg}");
    ExitCode::FAILURE
}

/// `dd-advisor screen-calib ...`
pub fn run(mut args: impl Iterator<Item = String>) -> ExitCode {
    match args.next().as_deref() {
        Some("labels") => {
            println!("probe labels (recognised by probes):");
            for l in ScreenLabel::ALL {
                println!("  {:<15} -> {}", l.name(), l.coarse().name());
            }
            println!("reference labels (separation only): {REFERENCE_LABELS:?}");
            ExitCode::SUCCESS
        }
        Some("extract") => cmd_extract(args),
        Some("build") => cmd_build(args),
        Some("read") => cmd_read(args),
        _ => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}

fn cmd_extract(mut args: impl Iterator<Item = String>) -> ExitCode {
    let (mut shot, mut label, mut out) = (None, None, None);
    while let Some(a) = args.next() {
        let slot = match a.as_str() {
            "--shot" => &mut shot,
            "--label" => &mut label,
            "--out" => &mut out,
            _ => return fail(&format!("unknown argument {a:?}\n{USAGE}")),
        };
        match args.next() {
            Some(v) => *slot = Some(v),
            None => return fail(&format!("{a} needs a value")),
        }
    }
    let (Some(shot), Some(label)) = (shot, label) else {
        return fail("extract needs --shot and --label");
    };
    let shot = PathBuf::from(shot);
    let out = out.map(PathBuf::from).unwrap_or_else(|| {
        let stem = shot
            .file_stem()
            .map_or("shot".into(), |s| s.to_string_lossy());
        PathBuf::from("logs/screen-calib").join(format!("{label}-{stem}.json"))
    });
    let result = load_png(&shot)
        .and_then(|s| extract(&s.frame(), &label))
        .and_then(|c| write_local(&out, &capture_to_json(&c)).map(|()| c));
    match result {
        Ok(c) => {
            println!(
                "{}: {} points of `{}` -> {}",
                shot.display(),
                c.points.len(),
                c.label,
                out.display()
            );
            ExitCode::SUCCESS
        }
        Err(e) => fail(&e),
    }
}

fn cmd_build(mut args: impl Iterator<Item = String>) -> ExitCode {
    let mut out = PathBuf::from("logs/screen-calib/probes.local.json");
    let mut files = Vec::new();
    while let Some(a) = args.next() {
        if a == "--out" {
            match args.next() {
                Some(v) => out = PathBuf::from(v),
                None => return fail("--out needs a value"),
            }
        } else {
            files.push(PathBuf::from(a));
        }
    }
    if files.is_empty() {
        return fail("build needs capture files");
    }
    let mut caps = Vec::new();
    for f in &files {
        match std::fs::read_to_string(f)
            .map_err(|e| e.to_string())
            .and_then(|t| capture_from_json(&t))
        {
            Ok(c) => caps.push(c),
            Err(e) => return fail(&format!("{}: {e}", f.display())),
        }
    }
    let built = build(&caps);
    for r in &built.reports {
        match &r.reason {
            None => println!(
                "{:<15} measured   {} probes from {} captures",
                r.label.name(),
                r.probes,
                r.captures
            ),
            Some(why) => println!("{:<15} unmeasured ({why})", r.label.name()),
        }
    }
    let mut bad = 0;
    for (c, s) in caps.iter().zip(&built.selfcheck) {
        if !s.ok {
            bad += 1;
            println!(
                "self-check FAILED: a `{}` capture read as {:?}",
                c.label, s.got
            );
        }
    }
    println!(
        "self-check: {} of {} captures read as expected (labels that stay unmeasured and reference screens must read as none)",
        built.selfcheck.len() - bad,
        built.selfcheck.len()
    );
    if let Err(e) = write_local(&out, &table_to_json(&built.table, &built.reports)) {
        return fail(&e);
    }
    println!("wrote {}", out.display());
    if bad > 0 {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

fn cmd_read(mut args: impl Iterator<Item = String>) -> ExitCode {
    let mut probes = None;
    let mut files = Vec::new();
    while let Some(a) = args.next() {
        if a == "--probes" {
            probes = args.next();
        } else {
            files.push(PathBuf::from(a));
        }
    }
    let Some(probes) = probes else {
        return fail("read needs --probes FILE");
    };
    let table = match load_table(Path::new(&probes)) {
        Ok(t) => t,
        Err(e) => return fail(&e),
    };
    println!(
        "recognisable labels: {:?}",
        table
            .recognisable()
            .iter()
            .map(|l| l.name())
            .collect::<Vec<_>>()
    );
    let mut code = ExitCode::SUCCESS;
    for f in files {
        match load_png(&f) {
            Ok(s) => {
                let fr = s.frame();
                let ctx = screen::read(&fr).context;
                let m = match_frame(&table, &fr);
                let r = combine(ctx, m);
                println!(
                    "{}: reader {} probes {:?} -> {}",
                    f.display(),
                    ctx.name(),
                    m,
                    r.map_or("unknown".to_string(), |r| format!(
                        "{} ({})",
                        r.screen.name(),
                        r.label.map_or("reader", |l| l.name())
                    ))
                );
            }
            Err(e) => {
                eprintln!("{e}");
                code = ExitCode::FAILURE;
            }
        }
    }
    code
}
