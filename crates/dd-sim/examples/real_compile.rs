//! Strict-compiles the first-dungeon fights of a real install (or a read-only
//! copy of one) and lists what strict mode rejects and why. Nothing is
//! written; the install is only read.
//!
//! `cargo run -p dd-sim --example real_compile -- <INSTALL_DIR> [mash file] [-v]`
//!
//! `-v` also lists the approximated items of every compiled fight.
//!
//! The mash file defaults to `dungeons/crypts/crypts.1.mash.darkest` (Ruins,
//! level 1; its `named:` rows hold the tutorial fights). Each `hall:`,
//! `room:`, `boss:`, `stall:` and `named:` row with `.types` becomes one
//! scenario against a fixed starter party (crusader, highwayman,
//! plague_doctor, vestal at level 0 equipment). The party is an assumption
//! for the check, not the user's roster.

use std::collections::BTreeMap;
use std::path::PathBuf;

use dd_sim::{Content, HeroSpec, Scenario, ScenarioError, SimRules, compile};

fn party() -> Vec<HeroSpec> {
    vec![
        HeroSpec::new(
            "crusader",
            &[
                "smite",
                "zealous_accusation",
                "stunning_blow",
                "battle_heal",
            ],
        ),
        HeroSpec::new(
            "highwayman",
            &[
                "wicked_slice",
                "pistol_shot",
                "point_blank_shot",
                "grape_shot_blast",
            ],
        ),
        HeroSpec::new(
            "plague_doctor",
            &[
                "noxious_blast",
                "plague_grenade",
                "blinding_gas",
                "battlefield_medicine",
            ],
        ),
        HeroSpec::new(
            "vestal",
            &[
                "mace_bash",
                "dazzling_light",
                "divine_grace",
                "gods_comfort",
            ],
        ),
    ]
}

fn main() {
    let mut args = std::env::args().skip(1);
    let Some(root) = args.next().map(PathBuf::from) else {
        eprintln!("usage: real_compile <INSTALL_DIR> [mash file relative to it]");
        std::process::exit(2);
    };
    let rest: Vec<String> = args.collect();
    let verbose = rest.iter().any(|a| a == "-v");
    let mash_rel = rest
        .iter()
        .find(|a| *a != "-v")
        .cloned()
        .unwrap_or_else(|| "dungeons/crypts/crypts.1.mash.darkest".to_owned());
    let data = match dd_data::load_dir(&root) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("load failed: {e}");
            std::process::exit(1);
        }
    };
    let content = Content::from_game_data(&data, SimRules::fallback());
    println!(
        "content: missing rules {:?}; fallback rules {:?}",
        content.report.missing_rules, content.report.fallback_rules
    );
    let text = match std::fs::read_to_string(root.join(&mash_rel)) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("cannot read {mash_rel}: {e}");
            std::process::exit(1);
        }
    };
    let mut fights: Vec<(String, Vec<String>)> = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        let Some((kind, rest)) = line.split_once(':') else {
            continue;
        };
        let Some(types) = rest.split(".types").nth(1) else {
            continue;
        };
        let name = rest
            .split(".name")
            .nth(1)
            .and_then(|s| s.split_whitespace().next())
            .map(|n| format!("{kind}:{n}"))
            .unwrap_or_else(|| format!("{kind}#{}", fights.len()));
        let ids: Vec<String> = types
            .split_whitespace()
            .take_while(|t| !t.starts_with('.'))
            .map(str::to_owned)
            .collect();
        fights.push((name, ids));
    }
    let mut ok = 0;
    let mut reasons: BTreeMap<String, usize> = BTreeMap::new();
    for (name, ids) in &fights {
        let sc = Scenario {
            heroes: party(),
            monsters: ids.clone(),
            max_rounds: Some(30),
            allow_retreat: true,
            torch: None,
        };
        match compile(&content, &sc, true) {
            Ok(c) => {
                ok += 1;
                println!(
                    "OK      {name} {ids:?} (approximated: {})",
                    c.report.approximated.len()
                );
                if verbose {
                    for a in &c.report.approximated {
                        println!("          ~ {a}");
                    }
                }
            }
            Err(ScenarioError::Unsupported(why)) => {
                println!("REJECT  {name} {ids:?}");
                for w in &why {
                    println!("          - {w}");
                    *reasons.entry(w.clone()).or_insert(0) += 1;
                }
            }
            Err(e) => {
                println!("ERROR   {name} {ids:?}: {e}");
                *reasons.entry(format!("{e}")).or_insert(0) += 1;
            }
        }
    }
    println!(
        "\n{ok} of {} fights compile in strict mode; rejection reasons (count):",
        fights.len()
    );
    for (w, n) in &reasons {
        println!("  {n:>3}  {w}");
    }
}
