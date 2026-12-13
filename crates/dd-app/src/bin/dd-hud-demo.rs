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
[--seconds N] [--no-window] [--follow-title TITLE] [--sample] [--rollouts N] \
[--headline both|expedition|campaign] [--settings FILE] \
[--exclude-from-capture] [--show-in-background] [--licenses]

  --out FILE.png        PNG to write (default: dd-hud-demo.png in the current folder)
  --size WxH            PNG size (default 1920x1080)
  --locale TAG          catalog locale: en, ko or auto (default auto: $DD_ADVISOR_LOCALE, then the
                        Windows UI language, then en)
  --seconds N           how long the Windows overlay stays (default 10, 0 = none)
  --no-window           only write the PNG
  --follow-title TITLE  follow this window's client area instead of the primary monitor
  --sample              use the fixed sample numbers instead of the rule Brain
  --rollouts N          simulator rollouts per legal action for the percents (default 200)
  --headline WHICH      headline numbers: both (default), expedition or campaign
  --settings FILE       settings file (`headline_scopes = ...`); --headline overrides it
  --exclude-from-capture  hide the overlay from screenshots/recordings (off by default,
                        so a screenshot shows the HUD; needs Windows 10 2004+)
  --show-in-background  with --follow-title: keep the overlay visible while another
                        app is in front (default: hidden)
  --licenses            print the font license (SIL OFL 1.1) and exit";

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
    headline: Option<dd_ui::HeadlineScopes>,
    settings: Option<PathBuf>,
    exclude_from_capture: bool,
    show_in_background: bool,
}

fn parse() -> Result<Args, String> {
    let mut a = Args {
        out: PathBuf::from("dd-hud-demo.png"),
        size: (1920, 1080),
        locale: "auto".into(),
        seconds: 10,
        window: true,
        follow: None,
        sample: false,
        rollouts: 200,
        headline: None,
        settings: None,
        exclude_from_capture: false,
        show_in_background: false,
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
            "--headline" => {
                let v = val("--headline")?;
                a.headline = Some(
                    dd_ui::HeadlineScopes::parse(&v)
                        .ok_or("--headline wants both, expedition or campaign")?,
                );
            }
            "--settings" => a.settings = Some(PathBuf::from(val("--settings")?)),
            "--exclude-from-capture" => a.exclude_from_capture = true,
            "--show-in-background" => a.show_in_background = true,
            "--licenses" => {
                println!(
                    "dd-hud-demo embeds the Inter font (Regular, SemiBold), \
                     Copyright The Inter Project Authors, under the SIL Open Font License 1.1:\n"
                );
                println!("{}", dd_ui::text::FONT_LICENSE);
                std::process::exit(0);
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
            per_action: true,
            ..AdviceOptions::default()
        },
    );
    m.notes.push("note-demo-anchors".into());
    Ok(m)
}

/// The headline readout of `scope` as text ("n/a" without a simulation).
fn headline_text(model: &HudModel, cat: &Catalog, scope: dd_ui::Scope) -> String {
    let w = model.win.iter().find(|w| w.scope == scope);
    match w.and_then(|w| w.p.map(|p| (p, w.ci95))) {
        Some((p, ci)) => cat.tr(&dd_ui::layout::estimate_message(p, ci)),
        None => "n/a".into(),
    }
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
    let cat = Catalog::for_locale(&dd_ui::i18n::auto_locale(&args.locale));
    // Best effort; without the system Hangul font Hangul shows as boxes.
    let (fonts, hangul) = FontSet::for_catalog(&cat);
    if cat.needs_hangul() && !hangul {
        eprintln!("warning: no Hangul font (malgun.ttf); Korean text will show as boxes");
    }
    let anchors = AnchorSet::demo_placeholder();
    let opts = LayoutOptions {
        headline_scopes: args.headline.unwrap_or_else(|| {
            args.settings
                .as_deref()
                .map(|p| dd_ui::Settings::load(p).headline_scopes)
                .unwrap_or_default()
        }),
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
        "dd-hud-demo {}: wrote {} ({w}x{h}, locale {}, {} action rows, headline {} / {}, uncalibrated)",
        env!("CARGO_PKG_VERSION"),
        args.out.display(),
        cat.locale(),
        model.actions.len(),
        headline_text(&model, &cat, dd_ui::Scope::Expedition),
        headline_text(&model, &cat, dd_ui::Scope::Campaign),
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
    use dd_ui::display::{aspect_class, min_scale_for_dpi};
    use dd_ui::win32::{self, GameWindow, OverlayOptions, Target};
    use std::time::Duration;

    let dpi_set = win32::enable_per_monitor_dpi_awareness();
    let overlay_opts = OverlayOptions {
        exclude_from_capture: args.exclude_from_capture,
        hide_when_game_not_foreground: !args.show_in_background,
    };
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
    println!(
        "showing the overlay for {} s (click-through; keep using the mouse and keyboard as usual)...",
        args.seconds
    );
    if matches!(target, Target::Window(_)) && !args.show_in_background {
        println!("(the overlay hides while another app is in front; click the followed window)");
    }
    let result = win32::run_for(
        Duration::from_secs(args.seconds),
        target,
        &overlay_opts,
        |w, h, dpi| {
            // Re-rendered on every size or monitor-DPI change (review m-1).
            opts.min_scale = min_scale_for_dpi(dpi);
            render_hud(renderer, model, cat, anchors, w, h, &opts)
                .map(|pm| dd_ui::to_bgra_premultiplied(&pm))
                .unwrap_or_default()
        },
    );
    match result {
        Ok(report) => {
            println!("--- PASTE-BACK SUMMARY (dd-hud-demo) ---");
            println!("dpi_awareness_set: {dpi_set}");
            println!("per_monitor_dpi_aware: {}", report.per_monitor_dpi_aware);
            println!("os_build: {:?}", win32::os_build_number());
            println!("capture_exclusion: {:?}", report.capture);
            match win32::primary_monitor() {
                Some((mon, dpi)) => println!(
                    "primary_monitor: {}x{} dpi {dpi} aspect {:?}",
                    mon.width(),
                    mon.height(),
                    aspect_class(mon.width(), mon.height())
                ),
                None => println!("primary_monitor: unknown"),
            }
            match report.last_geom {
                Some(g) => println!(
                    "followed_window: client {}x{} mode {:?} dpi {} caption {} minimized {} visible {} cloaked {} foreground {} aspect {:?}",
                    g.client.width(),
                    g.client.height(),
                    g.mode,
                    g.dpi,
                    g.has_caption,
                    g.minimized,
                    g.state.visible,
                    g.state.cloaked,
                    g.state.foreground_is_game,
                    aspect_class(g.client.width(), g.client.height())
                ),
                None => println!("followed_window: none"),
            }
            println!(
                "hidden_in_background_polls: {} last_hide: {:?} present_errors: {}",
                report.background_polls, report.last_hide, report.present_errors
            );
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
