//! Golden-image tests: the sample HUD rendered at several resolutions and
//! aspect ratios must match the PNGs in `tests/golden/`.
//!
//! Tests only read files. To (re)generate the goldens after an intended
//! visual change, run `DD_UI_BLESS=1 cargo test -p dd-ui --test golden`,
//! look at the PNGs, and commit them. Bless mode writes only into
//! `tests/golden/`.

use std::path::PathBuf;

use dd_ui::{AnchorSet, Catalog, FontSet, HudModel, LayoutOptions, Pixmap, Renderer, render_hud};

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

fn render(w: u32, h: u32) -> Pixmap {
    let opts = LayoutOptions {
        draw_untrusted_anchors: true,
        ..Default::default()
    };
    let mut r = Renderer::new(FontSet::embedded());
    render_hud(
        &mut r,
        &HudModel::sample(),
        &Catalog::english(),
        &AnchorSet::demo_placeholder(),
        w,
        h,
        &opts,
    )
    .expect("non-empty")
}

/// Round-trips through PNG so both sides went through the same
/// demultiply/premultiply step.
fn png_roundtrip(pm: &Pixmap) -> Pixmap {
    let bytes = pm.encode_png().expect("encode");
    Pixmap::decode_png(&bytes).expect("decode")
}

/// Pixels whose channels differ by more than `tol`.
fn diff(a: &Pixmap, b: &Pixmap, tol: u8) -> (usize, u8) {
    let mut n = 0;
    let mut max = 0u8;
    for (x, y) in a.data().chunks_exact(4).zip(b.data().chunks_exact(4)) {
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

#[test]
fn sample_hud_matches_goldens() {
    let bless = std::env::var_os("DD_UI_BLESS").is_some();
    let mut failures = Vec::new();
    for &(name, w, h) in CASES {
        let got = png_roundtrip(&render(w, h));
        let path = golden_dir().join(format!("{name}.png"));
        if bless {
            std::fs::create_dir_all(golden_dir()).expect("mkdir");
            std::fs::write(&path, got.encode_png().expect("encode")).expect("write golden");
            continue;
        }
        let bytes = std::fs::read(&path)
            .unwrap_or_else(|e| panic!("{}: {e} (bless with DD_UI_BLESS=1)", path.display()));
        let want = Pixmap::decode_png(&bytes).expect("golden decodes");
        assert_eq!((want.width(), want.height()), (w, h), "{name}: size");
        // Small tolerance for float differences between platforms
        // (Linux vs Windows CI); real layout changes move many pixels.
        let (n, max) = diff(&got, &want, 2);
        let limit = (w as usize * h as usize) / 2000;
        if n > limit {
            failures.push(format!(
                "{name}: {n} pixels differ (limit {limit}, max channel diff {max})"
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "golden mismatch:\n{}",
        failures.join("\n")
    );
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
