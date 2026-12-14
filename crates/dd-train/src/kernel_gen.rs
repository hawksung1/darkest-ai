//! Fight-kernel generator (sprint 2 item A2, planner.md 3.4): plays
//! `dd-sim` fights with a given policy and records the outcomes as a
//! [`dd_plan::kernel::KernelTable`].
//!
//! One key is (encounter, party, light band, party HP band, mode). For each
//! key the generator compiles the scenario with the band's representative
//! torch level, sets every hero's HP to the HP band's representative
//! fraction of max HP, and plays `samples` fights with seeds derived from
//! `(base_seed, key index, sample index)`. The result does not depend on the
//! thread count: keys are generated in parallel and inserted in a fixed
//! order.
//!
//! Fidelity: what is recorded is whatever the policy did in `dd-sim`
//! (including its approximations and unsupported-mechanic switches; with
//! `strict` an unsupported scenario is an error instead). The light band and
//! HP band are approximated by one representative value each. Combat item use
//! and retreat are the policy's business. The mode overlay is applied by the
//! caller through the `Content` it passes; the key only records which mode.

use dd_plan::kernel::{
    FightResult, FightSample, HeroDelta, HpBand, KernelError, KernelKey, KernelStamp, KernelTable,
    LightBand, ModeKey, party_label,
};
use dd_sim::reward::DefaultReward;
use dd_sim::rng::{Seed, splitmix64};
use dd_sim::state::{BattleState, Outcome};
use dd_sim::{Content, HeroSpec, Scenario, ScenarioError, compile, step};
use rayon::prelude::*;

/// A fight to record: an id (the kernel key's encounter) and the monsters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncounterSpec {
    /// Kernel encounter id.
    pub id: String,
    /// Monster ids, front first.
    pub monsters: Vec<String>,
}

/// Generator settings.
#[derive(Debug, Clone)]
pub struct GenConfig {
    /// Fights per key (1 to 65535).
    pub samples: u16,
    /// Root seed.
    pub base_seed: u64,
    /// Also generate every smaller party that keeps the rank order (a dead
    /// hero changes the party label; without subsets those keys are n/a in
    /// the expedition simulator).
    pub all_subsets: bool,
    /// Mode recorded in the key.
    pub mode: ModeKey,
    /// Light bands to generate.
    pub light_bands: Vec<LightBand>,
    /// HP bands to generate.
    pub hp_bands: Vec<HpBand>,
    /// Compile scenarios strictly (unsupported mechanics are an error).
    pub strict: bool,
    /// Policy decisions allowed per fight before it is recorded as
    /// truncated.
    pub max_decisions: u32,
    /// Stamp written into the table.
    pub stamp: KernelStamp,
}

impl GenConfig {
    /// All bands, base mode, no subsets, strict.
    pub fn new(samples: u16, base_seed: u64, stamp: KernelStamp) -> Self {
        Self {
            samples,
            base_seed,
            all_subsets: false,
            mode: ModeKey::Base,
            light_bands: LightBand::ALL.to_vec(),
            hp_bands: HpBand::ALL.to_vec(),
            strict: true,
            max_decisions: 2000,
            stamp,
        }
    }
}

/// Why generation failed.
#[derive(Debug, Clone, PartialEq)]
pub enum GenError {
    /// A setting is unusable.
    Config(&'static str),
    /// A scenario did not compile (or was unsupported in strict mode).
    Scenario {
        /// Encounter id.
        encounter: String,
        /// Party label.
        party: String,
        /// The compile error.
        error: ScenarioError,
    },
    /// The policy had no action at a decision.
    NoAction,
    /// The simulator refused an action.
    Action(String),
    /// The table refused an entry.
    Kernel(KernelError),
}

impl std::fmt::Display for GenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for GenError {}

/// A combat policy: an action index for the acting hero, `None` when it has
/// none.
pub type Policy<'a> = &'a (dyn Fn(&Content, &BattleState) -> Option<u8> + Sync);

struct Combo {
    party: Vec<HeroSpec>,
    encounter: usize,
    light: LightBand,
    hp: HpBand,
}

/// Plays one fight and returns its record.
fn play(
    content: &Content,
    template: &dd_sim::CompiledScenario,
    n: usize,
    starts: &[(i16, i16, i16)],
    seed: Seed,
    policy: Policy<'_>,
    max_decisions: u32,
) -> Result<FightSample, GenError> {
    let mut s = template.spawn(content, seed);
    let reward = DefaultReward::default();
    let mut decisions = 0u32;
    while !s.outcome.is_over() {
        if decisions >= max_decisions {
            break;
        }
        decisions += 1;
        let a = policy(content, &s).ok_or(GenError::NoAction)?;
        step(content, &mut s, a, &reward).map_err(|e| GenError::Action(format!("{e:?}")))?;
    }
    let result = match s.outcome {
        Outcome::Victory => FightResult::Win,
        Outcome::Defeat => FightResult::Defeat,
        Outcome::Retreat => FightResult::Retreat,
        Outcome::Truncated | Outcome::Ongoing => FightResult::Truncated,
    };
    let heroes = (0..n)
        .map(|i| {
            let (hp0, max, stress0) = starts[i];
            if !s.occupied(i) {
                HeroDelta {
                    loss_permille: permille(hp0, max),
                    stress: 0,
                    died: true,
                }
            } else {
                HeroDelta {
                    loss_permille: permille(hp0 - s.hp[i], max),
                    stress: s.stress[i].saturating_sub(stress0),
                    died: false,
                }
            }
        })
        .collect();
    Ok(FightSample {
        result,
        rounds: s.round,
        heroes,
    })
}

/// `x / max` in thousandths, rounded to nearest, within `i16`.
fn permille(x: i16, max: i16) -> i16 {
    let num = i32::from(x) * 1000;
    let m = i32::from(max.max(1));
    let r = if num >= 0 {
        (num + m / 2) / m
    } else {
        -((-num + m / 2) / m)
    };
    r.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16
}

fn gen_combo(
    content: &Content,
    encounters: &[EncounterSpec],
    cfg: &GenConfig,
    idx: usize,
    c: &Combo,
    policy: Policy<'_>,
) -> Result<(KernelKey, Vec<FightSample>), GenError> {
    let enc = &encounters[c.encounter];
    let classes: Vec<&str> = c.party.iter().map(|h| h.class.as_str()).collect();
    let label = party_label(&classes);
    let sc = Scenario {
        heroes: c.party.clone(),
        monsters: enc.monsters.clone(),
        max_rounds: None,
        allow_retreat: true,
        torch: Some(c.light.representative_level()),
    };
    let mut compiled = compile(content, &sc, cfg.strict).map_err(|error| GenError::Scenario {
        encounter: enc.id.clone(),
        party: label.clone(),
        error,
    })?;
    let n = c.party.len();
    let mut starts = Vec::with_capacity(n);
    for (i, start) in compiled.template.hp.iter_mut().take(n).enumerate() {
        let max = compiled.template.max_hp[i];
        if max < 1 {
            return Err(GenError::Config("a hero has max HP below 1"));
        }
        let hp = ((f64::from(max) * c.hp.representative_fraction()).round() as i16).clamp(1, max);
        *start = hp;
        starts.push((hp, max, compiled.template.stress[i]));
    }
    let mut samples = Vec::with_capacity(usize::from(cfg.samples));
    for k in 0..u64::from(cfg.samples) {
        let run = splitmix64(cfg.base_seed ^ splitmix64(idx as u64)).wrapping_add(k);
        samples.push(play(
            content,
            &compiled,
            n,
            &starts,
            Seed::single(run),
            policy,
            cfg.max_decisions,
        )?);
    }
    Ok((
        KernelKey {
            encounter: enc.id.clone(),
            party: label,
            light: c.light,
            hp: c.hp,
            mode: cfg.mode,
        },
        samples,
    ))
}

/// Generates a kernel table for every (party, encounter, light band, HP
/// band) combination.
pub fn generate(
    content: &Content,
    parties: &[Vec<HeroSpec>],
    encounters: &[EncounterSpec],
    cfg: &GenConfig,
    policy: Policy<'_>,
) -> Result<KernelTable, GenError> {
    if cfg.samples == 0 {
        return Err(GenError::Config("samples must be at least 1"));
    }
    if parties.is_empty() || encounters.is_empty() {
        return Err(GenError::Config("no party or no encounter"));
    }
    if cfg.light_bands.is_empty() || cfg.hp_bands.is_empty() {
        return Err(GenError::Config("no band"));
    }
    let mut combos = Vec::new();
    for party in parties {
        if party.is_empty() || party.len() > 4 {
            return Err(GenError::Config("party size"));
        }
        let masks: Vec<u8> = if cfg.all_subsets {
            (1u8..(1 << party.len())).collect()
        } else {
            vec![(1u8 << party.len()) - 1]
        };
        for mask in masks {
            let sub: Vec<HeroSpec> = party
                .iter()
                .enumerate()
                .filter(|(i, _)| mask & (1 << i) != 0)
                .map(|(_, h)| h.clone())
                .collect();
            for encounter in 0..encounters.len() {
                for &light in &cfg.light_bands {
                    for &hp in &cfg.hp_bands {
                        combos.push(Combo {
                            party: sub.clone(),
                            encounter,
                            light,
                            hp,
                        });
                    }
                }
            }
        }
    }
    let done: Result<Vec<_>, GenError> = combos
        .par_iter()
        .enumerate()
        .map(|(i, c)| gen_combo(content, encounters, cfg, i, c, policy))
        .collect();
    let mut table = KernelTable::new(cfg.stamp.clone());
    for (key, samples) in done? {
        table.insert(key, samples).map_err(GenError::Kernel)?;
    }
    Ok(table)
}
