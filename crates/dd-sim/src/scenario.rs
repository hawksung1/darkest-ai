//! Scenario builders (design doc section 8).

use crate::content::{Content, NONE16};
use crate::rng::{Seed, Streams};
use crate::sim;
use crate::state::{
    BattleState, BuffInst, Dot, MAX_BUFFS, MAX_DOTS, MAX_QUEUE, NO_SLOT, Outcome, SIDE, SLOTS,
    Stats, flag,
};

/// One hero of a scenario.
#[derive(Debug, Clone, PartialEq)]
pub struct HeroSpec {
    /// Class id.
    pub class: String,
    /// Weapon level (0-4).
    pub weapon_level: u8,
    /// Armour level (0-4).
    pub armour_level: u8,
    /// Selected skills `(id, level)`, at most 4.
    pub skills: Vec<(String, u8)>,
    /// Starting HP (`None` = full).
    pub hp: Option<i16>,
    /// Starting stress.
    pub stress: i16,
}

impl HeroSpec {
    /// A hero at level 0 equipment with the given skills at level 0.
    pub fn new(class: &str, skills: &[&str]) -> Self {
        HeroSpec {
            class: class.to_owned(),
            weapon_level: 0,
            armour_level: 0,
            skills: skills.iter().map(|s| ((*s).to_owned(), 0)).collect(),
            hp: None,
            stress: 0,
        }
    }
}

/// A fight: heroes and monsters, front to back.
#[derive(Debug, Clone, PartialEq)]
pub struct Scenario {
    /// Heroes, rank 1 first (1-4).
    pub heroes: Vec<HeroSpec>,
    /// Monster ids, front first (they must fit in 4 ranks).
    pub monsters: Vec<String>,
    /// Round cap (`None` = rules default).
    pub max_rounds: Option<u16>,
}

/// What a compiled scenario does not model exactly.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ScenarioReport {
    /// Mechanics the simulator cannot model.
    pub unsupported: Vec<String>,
    /// Simplifications applied.
    pub approximated: Vec<String>,
}

/// Errors that stop a scenario from compiling.
#[derive(Debug, Clone, PartialEq)]
pub enum ScenarioError {
    /// Unknown hero class.
    UnknownHero(String),
    /// Unknown monster.
    UnknownMonster(String),
    /// Unknown skill or level for a class.
    UnknownSkill(String, String, u8),
    /// A needed value is missing in the data (never defaulted).
    MissingData(String),
    /// Party or monster group does not fit.
    BadShape(String),
    /// Strict mode and the scenario uses unsupported mechanics.
    Unsupported(Vec<String>),
}

impl std::fmt::Display for ScenarioError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for ScenarioError {}

/// A ready-to-spawn scenario.
#[derive(Debug, Clone)]
pub struct CompiledScenario {
    /// Start state without RNG and before the first round.
    pub template: BattleState,
    /// Fidelity notes.
    pub report: ScenarioReport,
}

fn empty_state() -> BattleState {
    BattleState {
        class: [NONE16; SLOTS],
        hp: [0; SLOTS],
        max_hp: [0; SLOTS],
        stress: [0; SLOTS],
        flags: [0; SLOTS],
        size: [1; SLOTS],
        stats: [Stats::default(); SLOTS],
        mark: [0; SLOTS],
        guard_by: [NO_SLOT; SLOTS],
        guard_rounds: [0; SLOTS],
        riposte: [0; SLOTS],
        miss_streak: [0; SLOTS],
        bleed: [[Dot::default(); MAX_DOTS]; SLOTS],
        blight: [[Dot::default(); MAX_DOTS]; SLOTS],
        buffs: [[None::<BuffInst>; MAX_BUFFS]; SLOTS],
        skills: [[NONE16; 8]; SLOTS],
        uses: [[0; 8]; SLOTS],
        ready_round: [[0; 8]; SLOTS],
        line: [[NO_SLOT; SIDE]; 2],
        line_len: [0; 2],
        round: 0,
        queue: [NO_SLOT; MAX_QUEUE],
        queue_len: 0,
        queue_pos: 0,
        actor: NO_SLOT,
        outcome: Outcome::Ongoing,
        retreat_attempts: 0,
        max_rounds: 0,
        rng: Streams::from_seed(Seed::default()),
    }
}

/// Compiles a scenario. With `strict`, unsupported mechanics are an error.
pub fn compile(
    c: &Content,
    sc: &Scenario,
    strict: bool,
) -> Result<CompiledScenario, ScenarioError> {
    let mut s = empty_state();
    let mut rep = ScenarioReport::default();
    if sc.heroes.is_empty() || sc.heroes.len() > SIDE {
        return Err(ScenarioError::BadShape(format!(
            "{} heroes",
            sc.heroes.len()
        )));
    }
    for (i, h) in sc.heroes.iter().enumerate() {
        let ci = c
            .hero(&h.class)
            .ok_or_else(|| ScenarioError::UnknownHero(h.class.clone()))?;
        let def = &c.heroes[ci as usize];
        let missing = |what: &str| ScenarioError::MissingData(format!("{}: {what}", h.class));
        let w = def
            .weapons
            .get(h.weapon_level as usize)
            .copied()
            .flatten()
            .ok_or_else(|| missing("weapon level"))?;
        let a = def
            .armours
            .get(h.armour_level as usize)
            .copied()
            .flatten()
            .ok_or_else(|| missing("armour level"))?;
        let resist = def.resist.ok_or_else(|| missing("resistances"))?;
        let deathblow = def
            .deathblow
            .ok_or_else(|| missing("death_blow resistance"))?;
        if h.skills.len() > 4 {
            return Err(ScenarioError::BadShape("more than 4 skills".into()));
        }
        rep.unsupported
            .extend(def.unsupported.iter().map(|u| format!("{}: {u}", def.id)));
        if def.move_range.is_none() {
            rep.approximated.push(format!("{}: no move skill", def.id));
        }
        if def.dd_buffs.is_none() {
            rep.approximated
                .push(format!("{}: Death's Door fallback penalties", def.id));
        }
        for (e, (sid, lvl)) in h.skills.iter().enumerate() {
            let idx = def
                .skills
                .iter()
                .find(|k| &k.id == sid)
                .and_then(|k| k.levels.get(*lvl as usize).copied().flatten())
                .ok_or_else(|| ScenarioError::UnknownSkill(h.class.clone(), sid.clone(), *lvl))?;
            s.skills[i][e] = idx;
            rep.unsupported.extend(
                c.skill_unsupported(idx)
                    .into_iter()
                    .map(|u| format!("{}/{sid}: {u}", def.id)),
            );
        }
        if def.riposte != NONE16 {
            rep.unsupported.extend(
                c.skill_unsupported(def.riposte)
                    .into_iter()
                    .map(|u| format!("{} riposte: {u}", def.id)),
            );
        }
        s.class[i] = ci;
        s.max_hp[i] = a.hp;
        s.hp[i] = h.hp.unwrap_or(a.hp).clamp(0, a.hp);
        s.stress[i] = h.stress.clamp(0, c.rules.max_stress);
        s.flags[i] = flag::OCCUPIED | flag::HERO;
        if s.hp[i] == 0 {
            s.flags[i] |= flag::DEATHS_DOOR;
        }
        s.size[i] = 1;
        s.stats[i] = Stats {
            acc: w.acc,
            crit: w.crit,
            dodge: a.dodge,
            prot: a.prot,
            spd: w.spd + a.spd,
            dmg: w.dmg,
            resist,
            deathblow,
        };
        s.line[0][i] = i as u8;
    }
    s.line_len[0] = sc.heroes.len() as u8;
    if sc.monsters.is_empty() || sc.monsters.len() > SIDE {
        return Err(ScenarioError::BadShape(format!(
            "{} monsters",
            sc.monsters.len()
        )));
    }
    let mut ranks = 0u8;
    for (i, id) in sc.monsters.iter().enumerate() {
        let m = c
            .monster(id)
            .ok_or_else(|| ScenarioError::UnknownMonster(id.clone()))?;
        let def = &c.monsters[m as usize];
        let hp = def
            .hp
            .ok_or_else(|| ScenarioError::MissingData(format!("{id}: hp")))?;
        rep.unsupported
            .extend(def.unsupported.iter().map(|u| format!("{id}: {u}")));
        rep.approximated
            .extend(def.approximated.iter().map(|u| format!("{id}: {u}")));
        for &k in &def.skills[..def.n_skills as usize] {
            rep.unsupported.extend(
                c.skill_unsupported(k)
                    .into_iter()
                    .map(|u| format!("{id}/{}: {u}", c.skills[k as usize].id)),
            );
        }
        ranks += def.size;
        let slot = SIDE + i;
        sim::init_monster(c, &mut s, slot, m, hp);
        s.line[1][i] = slot as u8;
    }
    if ranks > 4 {
        return Err(ScenarioError::BadShape(format!(
            "monsters use {ranks} ranks"
        )));
    }
    s.line_len[1] = sc.monsters.len() as u8;
    s.max_rounds = sc.max_rounds.unwrap_or(c.rules.max_rounds);
    rep.unsupported.sort();
    rep.unsupported.dedup();
    rep.approximated.sort();
    rep.approximated.dedup();
    if strict && !rep.unsupported.is_empty() {
        return Err(ScenarioError::Unsupported(rep.unsupported));
    }
    Ok(CompiledScenario {
        template: s,
        report: rep,
    })
}

impl CompiledScenario {
    /// A fresh battle with the given seed, advanced to the first hero
    /// decision (or to the end, if monsters win before any hero acts).
    pub fn spawn(&self, c: &Content, seed: Seed) -> BattleState {
        let mut s = self.template;
        s.rng = Streams::from_seed(seed);
        sim::advance(c, &mut s);
        s
    }
}
