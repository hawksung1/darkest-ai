//! Synthetic images only: no screenshot or colour of the real game.

use super::calib::{self, Capture};
use super::*;

fn splitmix(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// A block-coloured "screen": 32x18 cells, each a colour derived from
/// `seed` (the screen's identity), plus a small per-`variant` jitter (the
/// same screen on another run).
fn synth(w: u32, h: u32, seed: u64, variant: u64, jitter: i32) -> Vec<u8> {
    let mut px = vec![255u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let (gx, gy) = (x * 32 / w, y * 18 / h);
            let cell = seed.wrapping_mul(1_000_003) ^ u64::from(gy * 32 + gx);
            let base = splitmix(cell);
            let jit = splitmix(cell ^ variant.wrapping_mul(0xABCD_EF01));
            let i = ((y * w + x) * 4) as usize;
            for k in 0..3 {
                let b = 20 + ((base >> (k * 8)) & 0xFF) as i32 % 216;
                let j = if jitter == 0 {
                    0
                } else {
                    ((jit >> (k * 8)) & 0xFF) as i32 % (2 * jitter + 1) - jitter
                };
                px[i + k] = (b + j).clamp(0, 255) as u8;
            }
        }
    }
    px
}

fn frame(px: &[u8], w: u32, h: u32) -> Frame<'_> {
    Frame {
        width: w,
        height: h,
        order: PixelOrder::Rgba,
        pixels: px,
    }
}

/// Labels used by the synthetic calibration and their seeds.
const SEEDS: [(&str, u64); 6] = [
    ("hamlet", 1),
    ("abbey", 2),
    ("prep_party", 3),
    ("camp_meal", 4),
    ("combat", 5),
    ("popup", 6),
];

fn captures(variants: &[u64]) -> Vec<Capture> {
    let mut out = Vec::new();
    for (label, seed) in SEEDS {
        for &v in variants {
            let px = synth(1280, 720, seed, v, 3);
            out.push(calib::extract(&frame(&px, 1280, 720), label).unwrap());
        }
    }
    out
}

fn built() -> calib::Built {
    calib::build(&captures(&[1, 2]))
}

#[test]
fn label_names_are_unique_canonical_and_round_trip() {
    let mut seen = std::collections::HashSet::new();
    for &l in ScreenLabel::ALL {
        assert!(seen.insert(l.name()), "duplicate {}", l.name());
        assert_eq!(ScreenLabel::parse(l.name()), Some(l));
        assert!(!l.name().contains(char::is_uppercase));
        // The probes never claim what the HP-bar reader owns.
        assert!(!matches!(
            l.coarse(),
            Screen::Combat | Screen::DungeonExplore
        ));
    }
    assert_eq!(ScreenLabel::parse("Hamlet"), None);
    assert_eq!(ScreenLabel::parse("combat"), None);
    assert_eq!(ScreenLabel::parse(" hamlet"), None);
    assert_eq!(ScreenLabel::ALL.len(), 20);
}

#[test]
fn the_committed_default_recognises_nothing() {
    let t = ProbeTable::unmeasured();
    assert!(t.recognisable().is_empty());
    // Probe positions exist (registry anchors) but every one is unmeasured.
    let hamlet = t
        .labels
        .iter()
        .find(|l| l.label == ScreenLabel::Hamlet)
        .unwrap();
    assert!(!hamlet.probes.is_empty());
    assert!(hamlet.probes.iter().all(|p| p.range.is_none()));
    // Whatever the frame, the answer is unknown.
    for seed in 0..5 {
        let px = synth(1280, 720, seed, 0, 0);
        assert_eq!(match_frame(&t, &frame(&px, 1280, 720)), Match::None);
    }
}

#[test]
fn calibration_makes_screens_recognisable_and_separates_them() {
    let b = built();
    assert!(b.selfcheck.iter().all(|s| s.ok), "{:?}", b.selfcheck);
    for l in ["hamlet", "abbey", "prep_party", "camp_meal"] {
        let l = ScreenLabel::parse(l).unwrap();
        let t = b.table.labels.iter().find(|e| e.label == l).unwrap();
        assert!(t.recognisable(), "{l:?}");
        assert!((MIN_PROBES..=calib::MAX_PROBES).contains(&t.probes.len()));
    }
    // A third run of each screen (never seen by the build) is recognised.
    for (label, seed) in SEEDS {
        let px = synth(1280, 720, seed, 99, 3);
        let m = match_frame(&b.table, &frame(&px, 1280, 720));
        match ScreenLabel::parse(label) {
            Some(l) => assert_eq!(m, Match::One(l), "{label}"),
            None => assert_eq!(m, Match::None, "{label} is a reference screen"),
        }
    }
    // A screen nobody captured reads as unknown, not as the nearest label.
    let px = synth(1280, 720, 777, 0, 0);
    assert_eq!(match_frame(&b.table, &frame(&px, 1280, 720)), Match::None);
}

#[test]
fn the_same_probes_read_a_scaled_frame() {
    let b = built();
    for (w, h) in [(1920, 1080), (1600, 900)] {
        let px = synth(w, h, 2, 7, 3);
        assert_eq!(
            match_frame(&b.table, &frame(&px, w, h)),
            Match::One(ScreenLabel::Abbey),
            "{w}x{h}"
        );
    }
}

#[test]
fn bgra_frames_read_like_rgba() {
    let b = built();
    let mut px = synth(1280, 720, 1, 5, 3);
    for p in px.as_chunks_mut::<4>().0.iter_mut() {
        p.swap(0, 2);
    }
    let f = Frame {
        width: 1280,
        height: 720,
        order: PixelOrder::Bgra,
        pixels: &px,
    };
    assert_eq!(match_frame(&b.table, &f), Match::One(ScreenLabel::Hamlet));
}

#[test]
fn a_label_without_enough_captures_stays_unmeasured_and_never_matches() {
    let mut caps = captures(&[1, 2]);
    // Drop one abbey capture: one capture is not independent evidence.
    let at = caps.iter().position(|c| c.label == "abbey").unwrap();
    caps.remove(at);
    let b = calib::build(&caps);
    let r = b
        .reports
        .iter()
        .find(|r| r.label == ScreenLabel::Abbey)
        .unwrap();
    assert!(r.reason.as_deref().unwrap().contains("1 captures"));
    assert!(!b.table.recognisable().contains(&ScreenLabel::Abbey));
    let px = synth(1280, 720, 2, 3, 3);
    assert_eq!(match_frame(&b.table, &frame(&px, 1280, 720)), Match::None);
    // Never captured at all: also unmeasured, reason says so.
    let r = b
        .reports
        .iter()
        .find(|r| r.label == ScreenLabel::Roster)
        .unwrap();
    assert_eq!(r.captures, 0);
    assert!(r.reason.is_some());
}

#[test]
fn nothing_to_separate_from_means_nothing_measured() {
    let only: Vec<Capture> = captures(&[1, 2])
        .into_iter()
        .filter(|c| c.label == "hamlet")
        .collect();
    let b = calib::build(&only);
    assert!(b.table.recognisable().is_empty());
    assert!(
        b.reports
            .iter()
            .find(|r| r.label == ScreenLabel::Hamlet)
            .and_then(|r| r.reason.as_deref())
            .is_some_and(|s| s.contains("no other screen"))
    );
}

#[test]
fn screens_that_look_alike_give_no_probes() {
    // Two labels painted identically: nothing separates them.
    let mut caps = Vec::new();
    for label in ["hamlet", "abbey"] {
        for v in [1, 2] {
            let px = synth(1280, 720, 9, v, 3);
            caps.push(calib::extract(&frame(&px, 1280, 720), label).unwrap());
        }
    }
    let b = calib::build(&caps);
    assert!(b.table.recognisable().is_empty());
}

#[test]
fn unstable_points_are_not_probes() {
    // The same screen with a wild jitter between runs: spread over the
    // limit everywhere, so no probe survives.
    let mut caps = Vec::new();
    for v in [1, 2, 3] {
        let px = synth(1280, 720, 1, v, 60);
        caps.push(calib::extract(&frame(&px, 1280, 720), "hamlet").unwrap());
    }
    for v in [1, 2] {
        let px = synth(1280, 720, 5, v, 0);
        caps.push(calib::extract(&frame(&px, 1280, 720), "combat").unwrap());
    }
    let b = calib::build(&caps);
    assert!(b.table.recognisable().is_empty());
}

#[test]
fn two_matching_labels_are_ambiguous_and_read_as_unknown() {
    let probes = |n: &str| -> Vec<Probe> {
        (0..MIN_PROBES)
            .map(|i| Probe {
                name: format!("{n}{i}"),
                x: 0.1 + 0.1 * i as f32,
                y: 0.5,
                range: Some(ColorRange {
                    lo: [0, 0, 0],
                    hi: [255, 255, 255],
                }),
            })
            .collect()
    };
    let t = ProbeTable {
        labels: vec![
            LabelProbes {
                label: ScreenLabel::Hamlet,
                probes: probes("a"),
            },
            LabelProbes {
                label: ScreenLabel::Abbey,
                probes: probes("b"),
            },
        ],
    };
    let px = synth(1280, 720, 1, 0, 0);
    let m = match_frame(&t, &frame(&px, 1280, 720));
    assert_eq!(m, Match::Ambiguous);
    assert_eq!(combine(Context::Unknown, m), None);
}

#[test]
fn one_unmeasured_probe_or_too_few_probes_disable_a_label() {
    let ok = |name: &str| Probe {
        name: name.into(),
        x: 0.5,
        y: 0.5,
        range: Some(ColorRange {
            lo: [0; 3],
            hi: [255; 3],
        }),
    };
    let mut probes: Vec<Probe> = (0..MIN_PROBES).map(|i| ok(&format!("p{i}"))).collect();
    let l = LabelProbes {
        label: ScreenLabel::Roster,
        probes: probes.clone(),
    };
    assert!(l.recognisable());
    probes[3].range = None;
    assert!(
        !LabelProbes {
            label: ScreenLabel::Roster,
            probes
        }
        .recognisable()
    );
    let few = LabelProbes {
        label: ScreenLabel::Roster,
        probes: (0..MIN_PROBES - 1).map(|i| ok(&format!("p{i}"))).collect(),
    };
    assert!(!few.recognisable());
}

#[test]
fn the_match_fraction_tolerates_a_few_misses_only() {
    // 10 probes, one fails: 90 % -> still matches; two fail: no match.
    let probes: Vec<Probe> = (0..10)
        .map(|i| Probe {
            name: format!("p{i}"),
            x: 0.5,
            y: 0.5,
            range: Some(ColorRange {
                lo: [100; 3],
                hi: [110; 3],
            }),
        })
        .collect();
    let t = ProbeTable {
        labels: vec![LabelProbes {
            label: ScreenLabel::Menu,
            probes,
        }],
    };
    let colour = |bad: usize| {
        move |p: &Probe| -> Option<[u8; 3]> {
            let i: usize = p.name[1..].parse().unwrap();
            Some(if i < bad { [0, 0, 0] } else { [105; 3] })
        }
    };
    assert_eq!(match_by(&t, colour(0)), Match::One(ScreenLabel::Menu));
    assert_eq!(match_by(&t, colour(1)), Match::One(ScreenLabel::Menu));
    assert_eq!(match_by(&t, colour(2)), Match::None);
    // A probe that cannot be read counts as a miss.
    assert_eq!(match_by(&t, |_| None), Match::None);
}

#[test]
fn odd_frames_are_unreadable() {
    let b = built();
    let px = synth(1280, 800, 1, 0, 3);
    assert_eq!(
        match_frame(&b.table, &frame(&px, 1280, 800)),
        Match::Unreadable
    );
    let px = synth(1280, 720, 1, 0, 3);
    let short = frame(&px[..px.len() - 4], 1280, 720);
    assert_eq!(match_frame(&b.table, &short), Match::Unreadable);
    assert_eq!(match_frame(&b.table, &frame(&[], 0, 0)), Match::Unreadable);
    assert!(calib::extract(&frame(&px, 1280, 720), "nonsense").is_err());
    let px = synth(1280, 800, 1, 0, 3);
    assert!(calib::extract(&frame(&px, 1280, 800), "hamlet").is_err());
}

fn reading(s: Screen) -> Option<Reading> {
    Some(Reading {
        screen: s,
        label: None,
        source: Source::Reader,
    })
}

#[test]
fn the_streak_needs_identical_readings_and_resets_on_unknown() {
    let mut st = Streak::default();
    let a = reading(Screen::Town);
    let b = reading(Screen::Prep);
    assert_eq!(st.push(a), None);
    assert_eq!(st.push(a), None);
    assert_eq!(st.push(a), a);
    assert_eq!(st.push(a), a);
    // A different reading restarts the count.
    assert_eq!(st.push(b), None);
    assert_eq!(st.push(a), None);
    assert_eq!(st.push(a), None);
    // One unknown frame in a run: back to zero, not "hold the last".
    assert_eq!(st.push(None), None);
    assert_eq!(st.push(a), None);
    assert_eq!(st.push(a), None);
    assert_eq!(st.push(a), a);
}

#[test]
fn combine_lets_the_reader_win_where_it_is_strong() {
    let hamlet = Match::One(ScreenLabel::Hamlet);
    let camp = Match::One(ScreenLabel::CampMeal);
    let loot = Match::One(ScreenLabel::Loot);
    // Combat is never overridden.
    assert_eq!(
        combine(Context::Combat, camp).unwrap().screen,
        Screen::Combat
    );
    // A popup stays a popup; loot and curio refine it, hamlet does not.
    assert_eq!(combine(Context::Popup, hamlet).unwrap().label, None);
    assert_eq!(
        combine(Context::Popup, hamlet).unwrap().screen,
        Screen::Popup
    );
    assert_eq!(
        combine(Context::Popup, loot).unwrap().label,
        Some(ScreenLabel::Loot)
    );
    // Hero bars without enemies: camp refines it, hamlet does not.
    let d = combine(Context::DungeonExplore, camp).unwrap();
    assert_eq!((d.screen, d.source), (Screen::Camp, Source::Probes));
    assert_eq!(
        combine(Context::DungeonExplore, hamlet).unwrap().screen,
        Screen::DungeonExplore
    );
    // Unknown reader: the probes decide, or nothing.
    let t = combine(Context::Unknown, hamlet).unwrap();
    assert_eq!(
        (t.screen, t.label),
        (Screen::Town, Some(ScreenLabel::Hamlet))
    );
    for m in [Match::None, Match::Ambiguous, Match::Unreadable] {
        assert_eq!(combine(Context::Unknown, m), None);
    }
    // The reader's own recognitions pass through.
    assert_eq!(
        combine(Context::DungeonExplore, Match::None)
            .unwrap()
            .screen,
        Screen::DungeonExplore
    );
    assert_eq!(
        combine(Context::Popup, Match::None).unwrap().screen,
        Screen::Popup
    );
}

#[test]
fn the_recogniser_reports_after_the_streak() {
    let b = built();
    let mut rec = ScreenRecogniser::new(b.table.clone());
    let px = synth(1280, 720, 3, 11, 3);
    let f = frame(&px, 1280, 720);
    assert_eq!(rec.push(&f, Context::Unknown), None);
    assert_eq!(rec.push(&f, Context::Unknown), None);
    let r = rec.push(&f, Context::Unknown).unwrap();
    assert_eq!(r.label, Some(ScreenLabel::PrepParty));
    assert_eq!(r.screen, Screen::Prep);
    // An unrecognised frame clears it at once.
    let other = synth(1280, 720, 4242, 0, 0);
    assert_eq!(rec.push(&frame(&other, 1280, 720), Context::Unknown), None);
    // The default table never reports a probe screen.
    let mut rec = ScreenRecogniser::new(ProbeTable::unmeasured());
    for _ in 0..5 {
        assert_eq!(rec.push(&f, Context::Unknown), None);
    }
}

#[test]
fn observation_carries_the_screen_and_a_phase_only_where_implied() {
    let o = |s| {
        observation_for(&Reading {
            screen: s,
            label: None,
            source: Source::Probes,
        })
    };
    let town = o(Screen::Town).unwrap();
    assert_eq!((town.phase, town.screen), (Phase::Town, Some(Screen::Town)));
    assert_eq!(o(Screen::Prep).unwrap().phase, Phase::Town);
    assert_eq!(o(Screen::Camp).unwrap().phase, Phase::Dungeon);
    assert_eq!(o(Screen::DungeonExplore).unwrap().phase, Phase::Dungeon);
    assert_eq!(o(Screen::Combat).unwrap().phase, Phase::Combat);
    // A popup or menu hides what is under it: no observation, no guess.
    assert_eq!(o(Screen::Popup), None);
    assert_eq!(o(Screen::Other), None);
    // Nothing else is filled in.
    assert!(town.heroes.is_empty() && town.enemies.is_empty() && town.torch.is_none());
}

#[test]
fn probes_file_round_trips_and_rejects_bad_input() {
    let b = built();
    let text = calib::table_to_json(&b.table, &b.reports).to_string();
    let back = calib::table_from_json(&text).unwrap();
    assert_eq!(back.recognisable(), b.table.recognisable());
    let px = synth(1280, 720, 4, 21, 3);
    assert_eq!(
        match_frame(&back, &frame(&px, 1280, 720)),
        Match::One(ScreenLabel::CampMeal)
    );
    // Unmeasured labels keep their reason in the file and stay unmeasured.
    assert!(text.contains("\"status\":\"unmeasured\""));
    let bad = [
        r#"{"format":"x","labels":{}}"#.to_string(),
        r#"{"format":"dd-screen-probes/1","labels":{"nowhere":{"status":"unmeasured"}}}"#.into(),
        r#"{"format":"dd-screen-probes/1","labels":{"hamlet":{"status":"yes","probes":[]}}}"#.into(),
        r#"{"format":"dd-screen-probes/1","labels":{"hamlet":{"status":"measured","probes":[{"name":"a","x":2.0,"y":0.5,"lo":[0,0,0],"hi":[1,1,1]}]}}}"#.into(),
        r#"{"format":"dd-screen-probes/1","labels":{"hamlet":{"status":"measured","probes":[{"name":"a","x":0.5,"y":0.5,"lo":[9,0,0],"hi":[1,1,1]}]}}}"#.into(),
        "not json".into(),
    ];
    for t in bad {
        assert!(calib::table_from_json(&t).is_err(), "{t}");
    }
    // A null range in a measured label loads as an unmeasured probe, which
    // disables the label.
    let t = r#"{"format":"dd-screen-probes/1","labels":{"hamlet":{"status":"measured","probes":[{"name":"a","x":0.5,"y":0.5,"lo":null,"hi":null}]}}}"#;
    assert!(calib::table_from_json(t).unwrap().recognisable().is_empty());
}

#[test]
fn capture_files_round_trip() {
    let px = synth(1280, 720, 1, 1, 3);
    let c = calib::extract(&frame(&px, 1280, 720), "hamlet").unwrap();
    let back = calib::capture_from_json(&calib::capture_to_json(&c).to_string()).unwrap();
    assert_eq!(back.label, "hamlet");
    assert_eq!(back.points.len(), c.points.len());
    assert_eq!(back.points[40].mean, c.points[40].mean);
    assert!(calib::capture_from_json("{}").is_err());
    // Anchors of the registry are among the candidate positions.
    assert!(c.points.iter().any(|p| p.name.starts_with("anchor:")));
    assert!(c.points.iter().any(|p| p.name == "g00_00"));
}

#[test]
fn outputs_are_only_written_under_logs() {
    use std::path::Path;
    assert!(calib::is_local_logs_path(Path::new(
        "logs/screen-calib/a.json"
    )));
    assert!(calib::is_local_logs_path(Path::new("/x/y/logs/a.json")));
    assert!(!calib::is_local_logs_path(Path::new("docs/a.json")));
    assert!(!calib::is_local_logs_path(Path::new("a.json")));
    assert!(!calib::is_local_logs_path(Path::new("logs/../docs/a.json")));
    assert!(!calib::is_local_logs_path(Path::new("mylogs/a.json")));
}

#[test]
fn the_cli_extracts_builds_and_reads_png_files() {
    use std::path::PathBuf;
    let dir: PathBuf = std::env::temp_dir()
        .join(format!("dd-screenrec-{}", std::process::id()))
        .join("logs");
    std::fs::create_dir_all(&dir).unwrap();
    let mut caps = Vec::new();
    for (label, seed) in SEEDS {
        for v in [1u64, 2] {
            let rgba = synth(1280, 720, seed, v, 3);
            let size = dd_ui::tiny_skia_size(1280, 720).unwrap();
            let pm = dd_ui::Pixmap::from_vec(rgba, size).unwrap();
            let png = dir.join(format!("{label}-{v}.png"));
            std::fs::write(&png, pm.encode_png().unwrap()).unwrap();
            let out = dir.join(format!("{label}-{v}.json"));
            let args = ["--shot", png.to_str().unwrap(), "--label", label, "--out"]
                .map(String::from)
                .into_iter()
                .chain([out.to_str().unwrap().to_string()]);
            let _ = calib::run(std::iter::once("extract".to_string()).chain(args));
            assert!(out.exists(), "{label} {v}");
            caps.push(out);
        }
    }
    let probes = dir.join("probes.local.json");
    let args = [
        "build".to_string(),
        "--out".into(),
        probes.to_str().unwrap().into(),
    ]
    .into_iter()
    .chain(caps.iter().map(|p| p.to_str().unwrap().to_string()));
    let _ = calib::run(args);
    let table = calib::load_table(&probes).unwrap();
    assert!(table.recognisable().contains(&ScreenLabel::Hamlet));
    // An output outside `logs` is refused and nothing is written.
    let outside = std::env::temp_dir().join(format!("dd-screenrec-{}-no.json", std::process::id()));
    let args = [
        "extract".to_string(),
        "--shot".into(),
        dir.join("hamlet-1.png").to_str().unwrap().into(),
        "--label".into(),
        "hamlet".into(),
        "--out".into(),
        outside.to_str().unwrap().into(),
    ];
    let _ = calib::run(args.into_iter());
    assert!(!outside.exists());
    // A wrong label writes nothing either.
    let bad = dir.join("bad.json");
    let args = [
        "extract".to_string(),
        "--shot".into(),
        dir.join("hamlet-1.png").to_str().unwrap().into(),
        "--label".into(),
        "market".into(),
        "--out".into(),
        bad.to_str().unwrap().into(),
    ];
    let _ = calib::run(args.into_iter());
    assert!(!bad.exists());
    let _ = std::fs::remove_dir_all(dir.parent().unwrap());
}
