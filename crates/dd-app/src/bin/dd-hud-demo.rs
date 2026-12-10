//! `dd-hud-demo`: renders a sample HUD to a PNG on any OS; on Windows it
//! also shows the HUD as a click-through, non-activating, topmost overlay
//! for a few seconds (over the primary monitor, or over a window you name).
//!
//! The advice comes from the rule Brain on a synthetic simulator fight
//! (not the real game); highlight positions are uncalibrated placeholders
//! and the HUD says so. Reads no game files, sends no input, captures
//! nothing. Developer tool: its console text is English only.

use std::path::PathBuf;
use std::process::ExitCode;

use dd_app::advice::{AdviceOptions, combat_model};
use dd_brain::RuleBrain;
use dd_sim::{Seed, compile, synthetic};
use dd_ui::{AnchorSet, Catalog, FontSet, HudModel, LayoutOptions, Renderer, render_hud};

const USAGE: &str = "usage: dd-hud-demo [--out FILE.png] [--size WxH] [--locale TAG] \
[--seconds N] [--no-window] [--follow-title TITLE] [--sample] [--rollouts N]

  --out FILE.png        PNG to write (default: dd-hud-demo.png in the current folder)
  --size WxH            PNG size (default 1920x1080)
  --locale TAG          catalog locale, e.g. en or ko (default en; ko is a stub)
  --seconds N           how long the Windows overlay stays (default 10, 0 = none)
  --no-window           only write the PNG
  --follow-title TITLE  follow this window's client area instead of the primary monitor
  --sample              use the fixed sample numbers instead of the rule Brain
  --rollouts N          simulator rollouts for the fight win probability (default 200)";

#[derive(Debug)]
struct Args {
    out: PathBuf,
    size: (u32, u32),
    locale: String,
    seconds: u64,
    window: bool,
    follow: Option<String>,
    sample: bool,
    rollouts: u32,
}

fn parse() -> Result<Args, String> {
    let mut a = Args {
        out: PathBuf::from("dd-hud-demo.png"),
        size: (1920, 1080),
        locale: "en".into(),
        seconds: 10,
        window: true,
        follow: None,
        sample: false,
        rollouts: 200,
    };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        let mut val = |name: &str| it.next().ok_or(format!("{name} needs a value"));
        match arg.as_str() {
            "--out" => a.out = PathBuf::from(val("--out")?),
            "--size" => {
                let v = val("--size")?;
                let (w, h) = v.split_once(['x', 'X']).ok_or("--size wants WxH")?;
                let w: u32 = w.parse().map_err(|_| "bad width")?;
                let h: u32 = h.parse().map_err(|_| "bad height")?;
                if !(64..=16384).contains(&w) || !(64..=16384).contains(&h) {
                    return Err("--size out of range (64..16384)".into());
                }
                a.size = (w, h);
            }
            "--locale" => a.locale = val("--locale")?,
            "--seconds" => a.seconds = val("--seconds")?.parse().map_err(|_| "bad --seconds")?,
            "--no-window" => a.window = false,
            "--follow-title" => a.follow = Some(val("--follow-title")?),
            "--sample" => a.sample = true,
            "--rollouts" => {
                a.rollouts = val("--rollouts")?.parse().map_err(|_| "bad --rollouts")?
            }
            "-h" | "--help" => return Err(String::new()),
            other => return Err(format!("unknown argument {other:?}")),
        }
    }
    Ok(a)
}

fn build_model(args: &Args) -> Result<HudModel, String> {
    if args.sample {
        return Ok(HudModel::sample());
    }
    let c = synthetic::content();
    let scen = synthetic::scenarios()
        .into_iter()
        .next()
        .ok_or("no synthetic scenario")?;
    let sc = compile(&c, &scen, true).map_err(|e| format!("scenario: {e:?}"))?;
    let s = sc.spawn(&c, Seed::single(1));
    let mut m = combat_model(
        &RuleBrain::default(),
        &c,
        &s,
        AdviceOptions {
            rollouts: args.rollouts,
            ..AdviceOptions::default()
        },
    );
    m.notes.push("note-demo-anchors".into());
    Ok(m)
}

fn main() -> ExitCode {
    let args = match parse() {
        Ok(a) => a,
        Err(e) => {
            if !e.is_empty() {
                eprintln!("error: {e}");
            }
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    let model = match build_model(&args) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
    };
    let cat = Catalog::for_locale(&args.locale);
    #[allow(unused_mut)]
    let mut fonts = FontSet::embedded();
    #[cfg(any(windows, feature = "win32-typecheck"))]
    if cat.locale() != "en"
        && let Some(bytes) = dd_ui::win32::system_hangul_font()
    {
        // Best effort; without it Hangul shows as boxes.
        let _ = fonts.add_fallback(bytes);
    }
    let anchors = AnchorSet::demo_placeholder();
    let opts = LayoutOptions {
        draw_untrusted_anchors: true,
        ..LayoutOptions::default()
    };
    let mut renderer = Renderer::new(fonts);

    let (w, h) = args.size;
    let Some(pm) = render_hud(&mut renderer, &model, &cat, &anchors, w, h, &opts) else {
        eprintln!("error: empty size");
        return ExitCode::FAILURE;
    };
    if let Err(e) = pm.save_png(&args.out) {
        eprintln!("error: writing {}: {e}", args.out.display());
        return ExitCode::FAILURE;
    }
    println!(
        "dd-hud-demo {}: wrote {} ({w}x{h}, locale {}, {} action rows, fight win {})",
        env!("CARGO_PKG_VERSION"),
        args.out.display(),
        cat.locale(),
        model.actions.len(),
        model.win[0]
            .p
            .map(|p| format!("{:.0}% (uncalibrated)", p * 100.0))
            .unwrap_or_else(|| "n/a".into()),
    );

    if args.window && args.seconds > 0 {
        return show(&args, &model, &cat, &anchors, &opts, &mut renderer);
    }
    ExitCode::SUCCESS
}

#[cfg(any(windows, feature = "win32-typecheck"))]
fn show(
    args: &Args,
    model: &HudModel,
    cat: &Catalog,
    anchors: &AnchorSet,
    opts: &LayoutOptions,
    renderer: &mut Renderer,
) -> ExitCode {
    use dd_ui::display::aspect_class;
    use dd_ui::win32::{self, GameWindow, Target};
    use std::time::Duration;

    let dpi_set = win32::enable_per_monitor_dpi_awareness();
    let target = match &args.follow {
        Some(title) => match GameWindow::find_by_title(title) {
            Some(gw) => Target::Window(gw),
            None => {
                eprintln!("no window titled {title:?}; using the primary monitor");
                Target::PrimaryMonitor
            }
        },
        None => Target::PrimaryMonitor,
    };
    let mut opts = opts.clone();
    if let Target::Window(gw) = target
        && let Some(g) = gw.geometry()
    {
        opts.min_scale = 0.85 * g.dpi as f32 / 96.0;
    }
    println!(
        "showing the overlay for {} s (click-through; keep using the mouse and keyboard as usual)...",
        args.seconds
    );
    let result = win32::run_for(Duration::from_secs(args.seconds), target, |w, h| {
        render_hud(renderer, model, cat, anchors, w, h, &opts)
            .map(|pm| dd_ui::to_bgra_premultiplied(&pm))
            .unwrap_or_default()
    });
    match result {
        Ok(geom) => {
            let mon = win32::primary_monitor_rect();
            println!("--- PASTE-BACK SUMMARY (dd-hud-demo) ---");
            println!("dpi_awareness_set: {dpi_set}");
            println!(
                "primary_monitor: {}x{} aspect {:?}",
                mon.width(),
                mon.height(),
                aspect_class(mon.width(), mon.height())
            );
            match geom {
                Some(g) => println!(
                    "followed_window: client {}x{} mode {:?} dpi {} caption {} minimized {} aspect {:?}",
                    g.client.width(),
                    g.client.height(),
                    g.mode,
                    g.dpi,
                    g.has_caption,
                    g.minimized,
                    aspect_class(g.client.width(), g.client.height())
                ),
                None => println!("followed_window: none"),
            }
            println!("--- END ---");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("overlay error: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(not(any(windows, feature = "win32-typecheck")))]
fn show(
    _args: &Args,
    _model: &HudModel,
    _cat: &Catalog,
    _anchors: &AnchorSet,
    _opts: &LayoutOptions,
    _renderer: &mut Renderer,
) -> ExitCode {
    println!("(the overlay window is Windows-only; PNG written)");
    ExitCode::SUCCESS
}
