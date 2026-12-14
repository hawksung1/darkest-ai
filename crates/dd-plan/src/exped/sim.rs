//! The expedition run loop, the deterministic batch runner and the batch
//! summary (A2). Rules and tags: `exped/mod.rs` and `docs/design/exped-sim.md`.

use std::ops::Range;

use dd_core::score::Estimate;
use dd_sim::camp::{self, CampHero, MealTable};
use dd_sim::rng::{Pcg32, splitmix64};

use super::{
    AmbushSpec, ExpedKind, ExpedRules, ExpedSpec, HeroSnap, Mechanic, Na, NaCounters, NaReason,
    RunOutcome, Step, use_torches,
};
use crate::kernel::{FightResult, FightSample, HpBand, KernelKey, KernelTable, LightBand};

/// Version string of the expedition simulator, written into reports.
pub const EXPED_MODEL_VERSION: &str = "exped-sim-v0";

/// Random stream purposes (mixed into the stream id).
const FIGHT: u64 = 1;
const HUNGER: u64 = 2;
const AMBUSH: u64 = 3;

/// A stream that depends only on the seed, the step index and the purpose, so
/// two supply plans on the same seed draw the same numbers at the same step.
fn stream(seed: u64, step: usize, purpose: u64) -> Pcg32 {
    Pcg32::new(
        splitmix64(seed ^ splitmix64((step as u64) | (purpose << 48))),
        splitmix64(purpose),
    )
}

fn na(mechanic: Mechanic, why: NaReason) -> Na {
    Na { mechanic, why }
}

#[derive(Debug, Clone)]
struct Hero {
    class: String,
    hp: i16,
    max_hp: i16,
    stress: i16,
    alive: bool,
}

/// Mutable state of one run.
#[derive(Debug)]
struct Run {
    heroes: Vec<Hero>,
    light: u8,
    food: u32,
    torches: u32,
    firewood: Option<u32>,
    buffer: u8,
    refusals: u8,
    camps_skipped: u8,
}

impl Run {
    fn alive(&self) -> usize {
        self.heroes.iter().filter(|h| h.alive).count()
    }

    /// The resolve test at 100 stress is not modelled (afflictions are
    /// unsupported): reaching it is n/a.
    fn check_stress(&self) -> Result<(), Na> {
        if self
            .heroes
            .iter()
            .any(|h| h.alive && h.stress >= RESOLVE_STRESS)
        {
            Err(na(Mechanic::Afflictions, NaReason::Unsupported))
        } else {
            Ok(())
        }
    }
}

/// Stress at which a hero makes the resolve test [wiki, second-hand].
const RESOLVE_STRESS: i16 = 100;

/// Whether the run goes on after a fight.
enum Flow {
    Continue,
    Ended(ExpedKind),
}

/// The expedition simulator: a kernel table, a meal table and the switches.
/// Shareable between threads.
#[derive(Debug)]
pub struct ExpedSim<'k> {
    kernel: &'k KernelTable,
    meals: MealTable,
    rules: ExpedRules,
    counters: NaCounters,
}

impl<'k> ExpedSim<'k> {
    /// A simulator over `kernel`, with the camp meal table of the game data
    /// (`MealTable::from_rules`) and the switches in `rules`.
    pub fn new(kernel: &'k KernelTable, meals: MealTable, rules: ExpedRules) -> Self {
        Self {
            kernel,
            meals,
            rules,
            counters: NaCounters::default(),
        }
    }

    /// The per-mechanic "n/a" counters.
    pub fn counters(&self) -> &NaCounters {
        &self.counters
    }

    /// The switches.
    pub fn rules(&self) -> &ExpedRules {
        &self.rules
    }

    /// One run. `Err(Na)` when the answer is not available; the matching
    /// counter is incremented.
    pub fn run(&self, spec: &ExpedSpec, seed: u64) -> Result<RunOutcome, Na> {
        let r = self.run_inner(spec, seed);
        if let Err(n) = &r {
            self.counters.bump(n.mechanic);
        }
        r
    }

    /// Runs `seeds` and returns the results in seed order. The result does
    /// not depend on `threads` (each run depends only on its seed; chunks are
    /// joined in order).
    pub fn run_batch(
        &self,
        spec: &ExpedSpec,
        seeds: Range<u64>,
        threads: usize,
    ) -> Vec<Result<RunOutcome, Na>> {
        let seeds: Vec<u64> = seeds.collect();
        if seeds.is_empty() {
            return Vec::new();
        }
        let threads = threads.clamp(1, seeds.len());
        if threads == 1 {
            return seeds.iter().map(|&s| self.run(spec, s)).collect();
        }
        let chunk = seeds.len().div_ceil(threads);
        std::thread::scope(|scope| {
            let handles: Vec<_> = seeds
                .chunks(chunk)
                .map(|c| {
                    scope.spawn(move || c.iter().map(|&s| self.run(spec, s)).collect::<Vec<_>>())
                })
                .collect();
            handles
                .into_iter()
                .flat_map(|h| h.join().expect("expedition worker panicked"))
                .collect()
        })
    }

    fn start(&self, spec: &ExpedSpec) -> Result<Run, Na> {
        let l = &self.rules.light;
        if l.start > 100 || l.cap > 100 || l.camp_reset > 100 {
            return Err(na(
                Mechanic::LightLoss,
                NaReason::Invalid("light above 100"),
            ));
        }
        if spec.party.is_empty() || spec.party.len() > 4 {
            return Err(na(Mechanic::SpecInput, NaReason::Invalid("party size")));
        }
        let missing = |f: &'static str| na(Mechanic::SpecInput, NaReason::MissingInput(f));
        let mut heroes = Vec::with_capacity(spec.party.len());
        for h in &spec.party {
            let HeroSnap {
                class,
                hp,
                max_hp,
                stress,
            } = h;
            let hp = hp.ok_or_else(|| missing("hero.hp"))?;
            let max_hp = max_hp.ok_or_else(|| missing("hero.max_hp"))?;
            let stress = stress.ok_or_else(|| missing("hero.stress"))?;
            if max_hp <= 0 || hp <= 0 || hp > max_hp || stress < 0 {
                return Err(na(Mechanic::SpecInput, NaReason::Invalid("hero values")));
            }
            heroes.push(Hero {
                class: class.clone(),
                hp,
                max_hp,
                stress,
                alive: true,
            });
        }
        let run = Run {
            heroes,
            light: l.start,
            food: spec.supplies.food.ok_or_else(|| missing("supplies.food"))?,
            torches: spec
                .supplies
                .torches
                .ok_or_else(|| missing("supplies.torches"))?,
            firewood: spec.supplies.firewood,
            buffer: self.rules.hunger.buffer_corridors,
            refusals: 0,
            camps_skipped: 0,
        };
        run.check_stress()?;
        Ok(run)
    }

    fn run_inner(&self, spec: &ExpedSpec, seed: u64) -> Result<RunOutcome, Na> {
        let mut run = self.start(spec)?;
        let mut kind = ExpedKind::Clear;
        let mut done = 0u16;
        for (idx, step) in spec.route.iter().enumerate() {
            let flow = match step {
                Step::Walk {
                    new_areas,
                    explored_areas,
                } => {
                    self.walk(&mut run, *new_areas, *explored_areas)?;
                    Flow::Continue
                }
                Step::Corridor { reentry } => self.corridor(&mut run, *reentry, seed, idx)?,
                Step::Fight { encounter, hallway } => {
                    if *hallway && run.light == 0 && self.rules.shambler_strict {
                        return Err(na(Mechanic::ShamblerAmbush, NaReason::Unsupported));
                    }
                    self.fight(&mut run, encounter, seed, idx, FIGHT)?
                }
                Step::Camp {
                    meal,
                    ambush,
                    skills,
                } => self.camp(&mut run, meal, ambush, *skills, seed, idx)?,
                Step::Curio => return Err(na(Mechanic::Curio, NaReason::Unsupported)),
                Step::Trap => return Err(na(Mechanic::Trap, NaReason::Unsupported)),
                Step::Obstacle => return Err(na(Mechanic::Obstacle, NaReason::Unsupported)),
                Step::Boss => return Err(na(Mechanic::Boss, NaReason::Unsupported)),
                Step::VoluntaryRetreat => {
                    return Err(na(Mechanic::VoluntaryRetreat, NaReason::Unsupported));
                }
            };
            done = done.saturating_add(1);
            if let Flow::Ended(k) = flow {
                kind = k;
                break;
            }
        }
        let deaths = run.heroes.iter().filter(|h| !h.alive).count() as u8;
        Ok(RunOutcome {
            kind,
            deaths,
            steps_done: done,
            light: run.light,
            food: run.food,
            torches: run.torches,
            firewood: run.firewood,
            hp_sum: run
                .heroes
                .iter()
                .filter(|h| h.alive)
                .map(|h| i32::from(h.hp))
                .sum(),
            stress_sum: run
                .heroes
                .iter()
                .filter(|h| h.alive)
                .map(|h| i32::from(h.stress))
                .sum(),
            hunger_refusals: run.refusals,
            camps_skipped: run.camps_skipped,
        })
    }

    fn walk(&self, run: &mut Run, new_areas: u16, explored: u16) -> Result<(), Na> {
        let l = &self.rules.light;
        let loss = u32::from(new_areas) * u32::from(l.new_area_loss)
            + u32::from(explored) * u32::from(l.explored_loss);
        run.light = run.light.saturating_sub(loss.min(255) as u8);
        let used = use_torches(&mut run.light, Some(run.torches), l)?;
        run.torches -= used;
        Ok(())
    }

    fn corridor(&self, run: &mut Run, reentry: bool, seed: u64, idx: usize) -> Result<Flow, Na> {
        if run.buffer > 0 {
            run.buffer -= 1;
            return Ok(Flow::Continue);
        }
        let h = &self.rules.hunger;
        let band = LightBand::from_level(run.light)
            .ok_or_else(|| na(Mechanic::LightLoss, NaReason::Invalid("light above 100")))?;
        let chance = if reentry {
            h.reentry_chance[band.index()]
        } else {
            h.first_entry_chance
                .ok_or_else(|| na(Mechanic::HungerFirstEntry, NaReason::Unsupported))?
        };
        let mut rng = stream(seed, idx, HUNGER);
        if !rng.chance(chance) {
            return Ok(Flow::Continue);
        }
        let cost = run.alive() as u32 * h.food_per_hero;
        if run.food >= cost {
            run.food -= cost;
            for hero in run.heroes.iter_mut().filter(|x| x.alive) {
                let heal = (h.eat_heal * f32::from(hero.max_hp)).round() as i16;
                hero.hp = hero.hp.saturating_add(heal).min(hero.max_hp);
            }
        } else {
            run.refusals = run.refusals.saturating_add(1);
            for hero in run.heroes.iter_mut().filter(|x| x.alive) {
                let loss = (h.refuse_hp_loss * f32::from(hero.max_hp)).round() as i16;
                let hp = hero.hp.saturating_sub(loss);
                if hp <= 0 && h.refusal_can_kill {
                    hero.alive = false;
                    hero.hp = 0;
                } else {
                    hero.hp = hp.max(1);
                }
                hero.stress = hero.stress.saturating_add(h.refuse_stress);
            }
        }
        run.buffer = h.buffer_corridors;
        if run.alive() == 0 {
            return Ok(Flow::Ended(ExpedKind::Wipe));
        }
        run.check_stress()?;
        Ok(Flow::Continue)
    }

    fn fight(
        &self,
        run: &mut Run,
        encounter: &str,
        seed: u64,
        idx: usize,
        purpose: u64,
    ) -> Result<Flow, Na> {
        let living: Vec<usize> = (0..run.heroes.len())
            .filter(|&i| run.heroes[i].alive)
            .collect();
        let mean = living
            .iter()
            .map(|&i| f64::from(run.heroes[i].hp) / f64::from(run.heroes[i].max_hp))
            .sum::<f64>()
            / living.len() as f64;
        let key = KernelKey {
            encounter: encounter.to_owned(),
            party: crate::kernel::party_label(
                &living
                    .iter()
                    .map(|&i| run.heroes[i].class.as_str())
                    .collect::<Vec<_>>(),
            ),
            light: LightBand::from_level(run.light)
                .ok_or_else(|| na(Mechanic::LightLoss, NaReason::Invalid("light above 100")))?,
            hp: HpBand::from_fraction(mean)
                .ok_or_else(|| na(Mechanic::HpCarryOver, NaReason::Invalid("hp fraction")))?,
            mode: self.rules.mode,
        };
        let samples = self
            .kernel
            .samples(&key)
            .ok_or_else(|| na(Mechanic::FightKernel, NaReason::KernelMiss))?;
        let pick = stream(seed, idx, purpose).below(samples.len() as u32) as usize;
        let sample: &FightSample = &samples[pick];
        if sample.heroes.len() != living.len() {
            return Err(na(Mechanic::FightKernel, NaReason::KernelShape));
        }
        if sample.result == FightResult::Truncated {
            return Err(na(Mechanic::FightKernel, NaReason::KernelTruncated));
        }
        for (&i, d) in living.iter().zip(&sample.heroes) {
            let h = &mut run.heroes[i];
            if d.died || sample.result == FightResult::Defeat {
                h.alive = false;
                h.hp = 0;
                continue;
            }
            let num = i32::from(d.loss_permille) * i32::from(h.max_hp);
            let loss = if num >= 0 {
                (num + 500) / 1000
            } else {
                -((-num + 500) / 1000)
            };
            h.hp = (i32::from(h.hp) - loss).clamp(1, i32::from(h.max_hp)) as i16;
            h.stress = h.stress.saturating_add(d.stress).max(0);
        }
        if run.alive() == 0 {
            return Ok(Flow::Ended(ExpedKind::Wipe));
        }
        run.check_stress()?;
        Ok(match sample.result {
            FightResult::Retreat => Flow::Ended(ExpedKind::Retreat),
            _ => Flow::Continue,
        })
    }

    fn camp(
        &self,
        run: &mut Run,
        meal: &str,
        ambush: &AmbushSpec,
        skills: bool,
        seed: u64,
        idx: usize,
    ) -> Result<Flow, Na> {
        if skills {
            return Err(na(Mechanic::CampSkills, NaReason::Unsupported));
        }
        if *ambush == AmbushSpec::Unknown {
            return Err(na(Mechanic::CampAmbush, NaReason::Unsupported));
        }
        let wood = run.firewood.ok_or_else(|| {
            na(
                Mechanic::SpecInput,
                NaReason::MissingInput("supplies.firewood"),
            )
        })?;
        if wood == 0 {
            // Camping without firewood is not a legal action: skip it, and say so.
            run.camps_skipped = run.camps_skipped.saturating_add(1);
            return Ok(Flow::Continue);
        }
        let row = self
            .meals
            .row(meal)
            .ok_or_else(|| na(Mechanic::CampMeal, NaReason::MissingInput("meal row")))?;
        let mut ch: Vec<CampHero> = run
            .heroes
            .iter()
            .map(|h| CampHero {
                hp: h.hp,
                max_hp: h.max_hp,
                stress: h.stress,
                alive: h.alive,
            })
            .collect();
        let alive = run.alive().min(255) as u8;
        let chosen = if camp::meal_cost(row, alive, &self.rules.camp) <= run.food {
            row
        } else {
            camp::best_affordable(&self.meals, alive, run.food, &self.rules.camp)
                .ok_or_else(|| na(Mechanic::CampMeal, NaReason::Invalid("no affordable meal")))?
        };
        camp::eat(chosen, &mut ch, &mut run.food, &self.rules.camp)
            .map_err(|_| na(Mechanic::CampMeal, NaReason::Invalid("meal not affordable")))?;
        for (h, c) in run.heroes.iter_mut().zip(&ch) {
            h.hp = c.hp;
            h.stress = c.stress;
            h.alive = c.alive;
        }
        run.firewood = Some(wood - 1);
        run.light = self.rules.light.camp_reset;
        run.buffer = self.rules.hunger.buffer_corridors;
        if run.alive() == 0 {
            return Ok(Flow::Ended(ExpedKind::Wipe));
        }
        run.check_stress()?;
        if let AmbushSpec::Fight(enc) = ambush
            && stream(seed, idx, AMBUSH).chance(self.rules.ambush_chance)
        {
            return self.fight(run, enc, seed, idx, AMBUSH);
        }
        Ok(Flow::Continue)
    }
}

/// Counts of a batch of runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct BatchSummary {
    /// Runs in the batch.
    pub runs: u32,
    /// Runs that ended `Clear`.
    pub clear: u32,
    /// Runs that ended `Retreat`.
    pub retreat: u32,
    /// Runs that ended `Wipe`.
    pub wipe: u32,
    /// Runs that were n/a.
    pub na: u32,
    /// Hero deaths summed over answered runs.
    pub deaths: u64,
}

impl BatchSummary {
    /// Summarises results.
    pub fn from_results(rs: &[Result<RunOutcome, Na>]) -> Self {
        let mut s = Self {
            runs: rs.len() as u32,
            ..Self::default()
        };
        for r in rs {
            match r {
                Ok(o) => {
                    match o.kind {
                        ExpedKind::Clear => s.clear += 1,
                        ExpedKind::Retreat => s.retreat += 1,
                        ExpedKind::Wipe => s.wipe += 1,
                    }
                    s.deaths += u64::from(o.deaths);
                }
                Err(_) => s.na += 1,
            }
        }
        s
    }

    /// P(clear) with its Wilson 95 % interval (`dd_core::score::Estimate`).
    /// `None` when any run was n/a or there were no runs: an estimate that
    /// dropped the n/a runs would be a guess (rule 3).
    pub fn clear_estimate(&self) -> Option<Estimate> {
        if self.na > 0 {
            return None;
        }
        Estimate::from_counts(self.clear, self.runs)
    }
}

/// Per-run clear flags in seed order (`None` for an n/a run).
pub fn clear_flags(rs: &[Result<RunOutcome, Na>]) -> Vec<Option<bool>> {
    rs.iter()
        .map(|r| r.as_ref().ok().map(|o| o.kind == ExpedKind::Clear))
        .collect()
}
