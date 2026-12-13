//! Golden tests: the sample HUD at several resolutions and aspect ratios
//! must match `tests/golden/`, in two ways:
//! 1. **Scene snapshot** (`<name>.scene.txt`), compared exactly: every text
//!    run (string, position, size, weight, color) and every rect. This is
//!    what catches content changes: one changed digit, swapped rows, the
//!    mode pill, a label (review M-1).
//! 2. **Pixels** (`<name>.png`), for raster regressions. The only tolerance
//!    is for anti-aliasing float differences between platforms (Linux vs
//!    Windows CI): channel difference > 2 on at most 0.002 % of the pixels
//!    (at least 8). A 1-point change in a percentage moves far more pixels
//!    than that (mutation tests below).
//!
//! Tests only read files. To (re)generate the goldens after an intended
//! change, run `DD_UI_BLESS=1 cargo test -p dd-ui --test golden`, look at
//! the PNGs and the diff of the `.scene.txt` files, and commit them. Bless
//! mode writes only into `tests/golden/`.

use std::path::PathBuf;

use dd_ui::{
    AnchorSet, Catalog, FontSet, HudModel, LayoutOptions, Pixmap, Renderer, Scene, layout,
};

/// (name, width, height): 16:9 at 720p/1080p/4K and 21:9 ultrawide.
const CASES: &[(&str, u32, u32)] = &[
    ("hud_1280x720", 1280, 720),
    ("hud_1920x1080", 1920, 1080),
    ("hud_2560x1080", 2560, 1080),
    ("hud_3840x2160", 3840, 2160),
];

fn golden_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("golden")
}

fn opts() -> LayoutOptions {
    LayoutOptions {
        draw_untrusted_anchors: true,
        ..Default::default()
    }
}

fn scene_of(model: &HudModel, w: u32, h: u32) -> Scene {
    layout(
        model,
        &Catalog::english(),
        &FontSet::embedded(),
        &AnchorSet::demo_placeholder(),
        w,
        h,
        &opts(),
    )
}

fn render_model(model: &HudModel, w: u32, h: u32) -> Pixmap {
    Renderer::new(FontSet::embedded())
        .render(&scene_of(model, w, h))
        .expect("non-empty")
}

fn render(w: u32, h: u32) -> Pixmap {
    render_model(&HudModel::sample(), w, h)
}

/// Round-trips through PNG so both sides went through the same
/// demultiply/premultiply step.
fn png_roundtrip(pm: &Pixmap) -> Pixmap {
    let bytes = pm.encode_png().expect("encode");
    Pixmap::decode_png(&bytes).expect("decode")
}

/// Pixels whose channels differ by more than `tol`, and the largest
/// channel difference.
fn diff(a: &Pixmap, b: &Pixmap, tol: u8) -> (usize, u8) {
    let mut n = 0;
    let mut max = 0u8;
    for (x, y) in a
        .data()
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.data().as_chunks::<4>().0)
    {
        let d = x
            .iter()
            .zip(y)
            .map(|(p, q)| p.abs_diff(*q))
            .max()
            .unwrap_or(0);
        max = max.max(d);
        if d > tol {
            n += 1;
        }
    }
    (n, max)
}

/// Channel difference treated as anti-aliasing noise.
const AA_TOL: u8 = 2;

/// Most pixels allowed above [`AA_TOL`]: 0.002 % of the image, at least 8
/// (1280x720: 18, 1920x1080: 41, 3840x2160: 165).
fn pixel_limit(w: u32, h: u32) -> usize {
    ((w as usize * h as usize) / 50_000).max(8)
}

/// `Err(reason)` if `got` differs from `want` beyond the AA tolerance.
fn pixels_match(got: &Pixmap, want: &Pixmap) -> Result<(), String> {
    if (got.width(), got.height()) != (want.width(), want.height()) {
        return Err("size differs".into());
    }
    let (n, max) = diff(got, want, AA_TOL);
    let limit = pixel_limit(got.width(), got.height());
    if n > limit {
        return Err(format!(
            "{n} pixels differ (limit {limit}, max channel diff {max})"
        ));
    }
    Ok(())
}

fn read_golden(name: &str, ext: &str) -> Vec<u8> {
    let path = golden_dir().join(format!("{name}.{ext}"));
    std::fs::read(&path)
        .unwrap_or_else(|e| panic!("{}: {e} (bless with DD_UI_BLESS=1)", path.display()))
}

#[test]
fn sample_hud_matches_goldens() {
    let bless = std::env::var_os("DD_UI_BLESS").is_some();
    let mut failures = Vec::new();
    for &(name, w, h) in CASES {
        let snap = scene_of(&HudModel::sample(), w, h).snapshot();
        let got = png_roundtrip(&render(w, h));
        if bless {
            std::fs::create_dir_all(golden_dir()).expect("mkdir");
            std::fs::write(
                golden_dir().join(format!("{name}.png")),
                got.encode_png().expect("encode"),
            )
            .expect("write golden");
            std::fs::write(golden_dir().join(format!("{name}.scene.txt")), &snap)
                .expect("write snapshot");
            continue;
        }
        // Git may check text files out with CRLF on Windows.
        let want_snap = String::from_utf8(read_golden(name, "scene.txt"))
            .expect("utf-8")
            .replace("\r\n", "\n");
        if snap != want_snap {
            let first = snap
                .lines()
                .zip(want_snap.lines())
                .find(|(a, b)| a != b)
                .map(|(a, b)| format!("got  {a}\nwant {b}"))
                .unwrap_or_else(|| "line count differs".into());
            failures.push(format!("{name}: scene snapshot differs:\n{first}"));
        }
        let want = Pixmap::decode_png(&read_golden(name, "png")).expect("golden decodes");
        assert_eq!((want.width(), want.height()), (w, h), "{name}: size");
        if let Err(e) = pixels_match(&got, &want) {
            failures.push(format!("{name}: {e}"));
        }
    }
    assert!(
        failures.is_empty(),
        "golden mismatch:\n{}",
        failures.join("\n")
    );
}

/// Review M-1 mutation tests: each small content change must fail **both**
/// comparisons against the golden at 1080p, and the snapshot at every size.
#[test]
fn small_content_changes_fail_the_golden_comparison() {
    use dd_ui::AssistMode;
    type Mutation = (&'static str, fn(&mut HudModel));
    let mutations: &[Mutation] = &[
        ("top action 46% -> 47%", |m| m.actions[0].pct = Some(47)),
        ("headline expedition n/a -> 84%", |m| {
            m.win[0].p = Some(0.84)
        }),
        ("rows 6 and 7 swapped", |m| m.actions.swap(5, 6)),
        ("mode pill Advice -> Auto-play", |m| {
            m.mode = AssistMode::Auto
        }),
        ("latency 3.4 -> 3.5 ms", |m| m.latency_ms = Some(3.5)),
        ("move to rank 2 -> rank 3", |m| {
            m.actions[4].label = dd_ui::Message::new("action-move").arg("rank", 3)
        }),
    ];
    for &(name, w, h) in CASES {
        let want_snap = String::from_utf8(read_golden(name, "scene.txt"))
            .expect("utf-8")
            .replace("\r\n", "\n");
        let want_png = Pixmap::decode_png(&read_golden(name, "png")).expect("golden decodes");
        for (what, f) in mutations {
            let mut m = HudModel::sample();
            f(&mut m);
            assert_ne!(
                scene_of(&m, w, h).snapshot(),
                want_snap,
                "{name}: snapshot missed {what}"
            );
            if (w, h) == (1920, 1080) {
                let got = png_roundtrip(&render_model(&m, w, h));
                assert!(
                    pixels_match(&got, &want_png).is_err(),
                    "{name}: pixel comparison missed {what}"
                );
            }
        }
    }
}

#[test]
fn rendering_is_deterministic() {
    let a = render(1280, 720);
    let b = render(1280, 720);
    assert_eq!(a.data(), b.data());
}

#[test]
fn hud_occupies_the_same_share_of_screen_at_each_resolution() {
    // Opaque pixel share of the 16:9 renders stays close: the HUD scales
    // with the client height (720p is held at the minimum scale 0.85, so it
    // gets a somewhat larger share).
    let share = |w, h| {
        let pm = render(w, h);
        let n = pm.pixels().iter().filter(|p| p.alpha() > 128).count();
        n as f64 / f64::from(w * h)
    };
    let (a, b, c) = (share(1280, 720), share(1920, 1080), share(3840, 2160));
    assert!(a > 0.02 && a < 0.25, "{a}");
    assert!((c - b).abs() / b < 0.1, "{b} {c}");
    assert!(
        a >= b && a / b < (0.85f64 / (720.0 / 1080.0)).powi(2) * 1.1,
        "{a} {b}"
    );
}

/// The measured DD1 layout (`AnchorSet::dd1_16x9`) with the sample model:
/// top-3 actions outlined (gold, silver, bronze), exactly one "rank · score"
/// badge per action on the clickable the player ends on, nothing else
/// labeled. Scene snapshots at 1280x720 (the measured size) and 1920x1080
/// (same relative spots), compared exactly; `DD_UI_BLESS=1` regenerates.
#[test]
fn dd1_layout_badges_match_goldens() {
    for (name, w, h) in [
        ("dd1_1280x720", 1280u32, 720u32),
        ("dd1_1920x1080", 1920, 1080),
    ] {
        let sc = layout(
            &HudModel::sample(),
            &Catalog::english(),
            &FontSet::embedded(),
            &AnchorSet::dd1_for_client(w, h),
            w,
            h,
            &LayoutOptions::default(),
        );
        let badges = sc
            .snapshot()
            .lines()
            .filter(|l| l.starts_with("text") && l.contains("#181008ff") && l.contains(" · "))
            .count();
        assert!(badges <= 3, "{name}: {badges} badges");
        // Only the measured size draws (review M-3); 1080p draws nothing.
        assert_eq!(!sc.highlights.is_empty(), w == 1280, "{name}");
        let path = golden_dir().join(format!("{name}.scene.txt"));
        let snap = sc.snapshot();
        if std::env::var_os("DD_UI_BLESS").is_some() {
            std::fs::write(&path, &snap).expect("write golden");
        }
        let want = std::fs::read_to_string(&path)
            .expect("golden missing; run with DD_UI_BLESS=1")
            .replace("\r\n", "\n");
        assert_eq!(snap, want, "{name}");
    }
    // A non-16:9 client gets no highlights at all (no calibration).
    let sc = layout(
        &HudModel::sample(),
        &Catalog::english(),
        &FontSet::embedded(),
        &AnchorSet::dd1_for_client(2560, 1080),
        2560,
        1080,
        &LayoutOptions::default(),
    );
    assert!(sc.highlights.is_empty());
}

// ---- Korean catalog ----------------------------------------------------

fn ko_scene(model: &HudModel, fonts: &FontSet, w: u32, h: u32) -> Scene {
    layout(
        model,
        &Catalog::for_locale("ko"),
        fonts,
        &AnchorSet::demo_placeholder(),
        w,
        h,
        &opts(),
    )
}

/// Every text run of a scene, one per line, without positions (positions
/// depend on the font that draws Hangul, which differs per machine).
fn texts(sc: &Scene) -> String {
    let mut out = String::new();
    for it in &sc.items {
        if let dd_ui::layout::Item::Text { text, .. } = it {
            out.push_str(text);
            out.push('\n');
        }
    }
    out
}

/// Golden of the Korean sample HUD (the strings only; `DD_UI_BLESS=1`
/// regenerates). The sample model has every scope row, the source lines,
/// the badge and the ranked actions, so a changed or missing ko key shows.
#[test]
fn ko_sample_hud_texts_match_golden() {
    let sc = ko_scene(&HudModel::sample(), &FontSet::embedded(), 1920, 1080);
    let got = texts(&sc);
    let path = golden_dir().join("hud_ko_1920x1080.texts.txt");
    if std::env::var_os("DD_UI_BLESS").is_some() {
        std::fs::write(&path, &got).expect("write golden");
    }
    let want = std::fs::read_to_string(&path)
        .expect("golden missing; run with DD_UI_BLESS=1")
        .replace("\r\n", "\n");
    assert_eq!(got, want);
    for s in [
        "클리어 승률",
        "원정 승률",
        "캠페인 승률",
        "해당 없음: 원정 시뮬레이션 없음",
        "추천 행동",
        "미보정",
    ] {
        assert!(got.lines().any(|l| l == s), "missing {s:?}");
    }
    // The English scene differs, so the test would notice a locale mix-up.
    assert_ne!(got, texts(&scene_of(&HudModel::sample(), 1920, 1080)));
}

/// With every score kind the hint line uses its ko key, none shows an
/// English or raw-key fallback.
#[test]
fn ko_hints_for_every_score_kind() {
    use dd_ui::ScoreKind;
    let want = [
        (ScoreKind::Probability, "정책 확률 %"),
        (ScoreKind::RuleScore, "규칙 점수"),
        (ScoreKind::RankOnly, "순위만 표시"),
        (ScoreKind::BestPress, "지금 누를 확률"),
    ];
    for (kind, label) in want {
        let mut m = HudModel::sample();
        m.score_kind = kind;
        let t = texts(&ko_scene(&m, &FontSet::embedded(), 1920, 1080));
        assert!(t.lines().any(|l| l == label), "{kind:?}: {label}\n{t}");
    }
}

/// Hangul glyphs are about one em wide; a wide font (Malgun) must still fit
/// the left label column without an ellipsis at the smallest UI scale
/// (720p is held at 0.85). Uses an em-per-Hangul-char upper bound because
/// the embedded Inter has no Hangul.
#[test]
fn ko_scope_labels_fit_the_label_column() {
    let cat = Catalog::for_locale("ko");
    let px = (14.0f32 * 0.85).round();
    let label_w = 112.0 * 0.85 - 4.0 * 0.85;
    for key in ["headline-expedition", "headline-campaign"] {
        let s = cat.tr(&key.into());
        let em = s.chars().filter(|c| *c != ' ').count() as f32 * px + 0.4 * px;
        assert!(em <= label_w, "{key}: {s} needs ~{em}px of {label_w}px");
    }
}

/// With a real Hangul font (Windows `malgun.ttf`, or a Noto CJK on Linux)
/// the fallback is used for Hangul and the HUD draws; skipped when no such
/// font is installed (CI images differ). Fonts are only read, never copied.
#[test]
fn ko_hud_uses_a_system_hangul_font_when_present() {
    let candidates = [
        r"C:\Windows\Fonts\malgun.ttf",
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/truetype/nanum/NanumGothic.ttf",
    ];
    let cat = Catalog::for_locale("ko");
    let Some(bytes) = candidates.iter().find_map(|p| std::fs::read(p).ok()) else {
        eprintln!("no system Hangul font here; skipping");
        return;
    };
    let (fonts, added) = FontSet::for_catalog_with(&cat, || Some(bytes));
    assert!(added);
    assert_eq!(fonts.pick('A', dd_ui::text::Weight::Regular), 0);
    assert_eq!(fonts.pick('전', dd_ui::text::Weight::Regular), 2);
    let sc = ko_scene(&HudModel::sample(), &fonts, 1280, 720);
    let t = texts(&sc);
    assert!(t.contains("원정 승률"), "{t}");
    assert!(!t.lines().any(|l| l.ends_with("승률…")), "{t}");
    let pm = Renderer::new(fonts).render(&sc).expect("pixmap");
    assert!(pm.pixels().iter().any(|p| p.alpha() > 128));
}

/// The font wiring: Korean asks for a Hangul font, English never loads one,
/// and a font that fails to parse is not fatal.
#[test]
fn font_set_for_catalog_loads_hangul_only_for_ko() {
    let en = Catalog::english();
    let ko = Catalog::for_locale("ko");
    let (_, added) = FontSet::for_catalog_with(&en, || panic!("English must not load a font"));
    assert!(!added);
    let (_, added) = FontSet::for_catalog_with(&ko, || None);
    assert!(!added);
    let (_, added) = FontSet::for_catalog_with(&ko, || Some(vec![1, 2, 3]));
    assert!(!added);
    let (f, added) = FontSet::for_catalog_with(&ko, || Some(dd_ui::text::INTER_REGULAR.to_vec()));
    assert!(added);
    // A fallback is consulted only for characters Inter lacks.
    assert_eq!(f.pick('A', dd_ui::text::Weight::Regular), 0);
}
