//! Scenario builders (design doc section 8).

use crate::content::{Content, NONE16};
use crate::items::{ItemStack, MAX_ITEM_SLOTS};
use crate::rng::{Seed, Streams};
use crate::sim;
use crate::stall::StallState;
use crate::state::{
    BattleState, BuffInst, Dot, MAX_BUFFS, MAX_DOTS, MAX_QUEUE, NO_SLOT, Outcome, SIDE, SLOTS,
    Stats, TORCH_MAX, TORCH_UNKNOWN, flag,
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
    /// Equipped trinket ids (max 2 in the game); resolved against the
    /// content, unresolved ones are reported.
    pub trinkets: Vec<String>,
    /// Resolve level 0-6 (`None` = unknown: resistances stay at the data's
    /// base values and the scenario reports it).
    pub level: Option<u8>,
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
            trinkets: Vec::new(),
            level: Some(0),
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
    /// The party may retreat from this fight (some fights forbid it
    /// [unverified which]); the action also needs `SimRules::allow_retreat`.
    pub allow_retreat: bool,
    /// Torch level at the start of the fight (0-100), `None` if unknown.
    /// Torch skills change it; with `None` it stays unknown.
    pub torch: Option<u8>,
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
        horror: [[Dot::default(); MAX_DOTS]; SLOTS],
        buffs: [[None::<BuffInst>; MAX_BUFFS]; SLOTS],
        life_rounds: [0; SLOTS],
        diseases: [0; SLOTS],
        buffs_dropped: 0,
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
        retreat_allowed: true,
        max_rounds: 0,
        torch: TORCH_UNKNOWN,
        items: [ItemStack::EMPTY; MAX_ITEM_SLOTS],
        surprise: 0,
        stall: StallState::default(),
        affliction: crate::affliction::AfflictionState::default(),
        rng: Streams::from_seed(Seed::default()),
    }
}

/// Largest accepted round cap (round and cooldown counters stay far from
/// `u16::MAX`).
pub const MAX_ROUNDS_CAP: u16 = u16::MAX - 256;

/// Adds the reasons of a monster and its skills (including its riposte).
fn monster_reasons(c: &Content, m: u16, prefix: &str, rep: &mut ScenarioReport) {
    let def = &c.monsters[m as usize];
    rep.unsupported.extend(
        def.unsupported
            .iter()
            .map(|u| format!("{prefix}{}: {u}", def.id)),
    );
    rep.approximated.extend(
        def.approximated
            .iter()
            .map(|u| format!("{prefix}{}: {u}", def.id)),
    );
    let skills = def.skills[..def.n_skills as usize]
        .iter()
        .copied()
        .chain((def.riposte != NONE16).then_some(def.riposte));
    for k in skills {
        let name = &c.skills[k as usize].id;
        rep.unsupported.extend(
            c.skill_unsupported(k)
                .into_iter()
                .map(|u| format!("{prefix}{}/{name}: {u}", def.id)),
        );
        rep.approximated.extend(
            c.skill_approximated(k)
                .into_iter()
                .map(|u| format!("{prefix}{}/{name}: {u}", def.id)),
        );
    }
}

/// Monsters a skill list can summon.
fn skill_summons(c: &Content, skills: impl Iterator<Item = u16>) -> Vec<u16> {
    let mut out = Vec::new();
    for k in skills {
        let sk = &c.skills[k as usize];
        out.extend(c.summons_of(&sk.effects[..sk.n_effects as usize]));
    }
    out
}

/// Compiles a scenario. With `strict`, unsupported mechanics are an error.
///
/// The report covers every unit that can appear in the fight: the listed
/// monsters, everything they can summon (transitively) and their corpse
/// classes, plus `rules.json` keys whose absence switches a rule off
/// (unsupported unless in `Content::allowed_missing_rules`).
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
        let mut resist = def.resist.ok_or_else(|| missing("resistances"))?;
        let deathblow = def
            .deathblow
            .ok_or_else(|| missing("death_blow resistance"))?;
        if h.skills.len() > 4 {
            return Err(ScenarioError::BadShape("more than 4 skills".into()));
        }
        rep.unsupported
            .extend(def.unsupported.iter().map(|u| format!("{}: {u}", def.id)));
        rep.approximated
            .extend(def.approximated.iter().map(|u| format!("{}: {u}", def.id)));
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
            rep.approximated.extend(
                c.skill_approximated(idx)
                    .into_iter()
                    .map(|u| format!("{}/{sid}: {u}", def.id)),
            );
            if !skill_summons(c, std::iter::once(idx)).is_empty() {
                rep.unsupported
                    .push(format!("{}/{sid}: summon by a hero", def.id));
            }
        }
        if def.riposte != NONE16 {
            rep.unsupported.extend(
                c.skill_unsupported(def.riposte)
                    .into_iter()
                    .map(|u| format!("{} riposte: {u}", def.id)),
            );
            rep.approximated.extend(
                c.skill_approximated(def.riposte)
                    .into_iter()
                    .map(|u| format!("{} riposte: {u}", def.id)),
            );
        }
        // Resolve level: the data's resistances are the level-0 values
        // [unverified]; each level adds `resolve_resist_per_level` to five of
        // them (rules doc). An unknown level is reported, not guessed.
        match h.level {
            Some(l) if l <= 6 => {
                if l > 0 {
                    rep.approximated.push(format!(
                        "{}: resolve level growth +10%/level on five resistances [unverified]",
                        def.id
                    ));
                }
                let g = f32::from(l) * c.rules.resolve_resist_per_level;
                resist.stun += g;
                resist.blight += g;
                resist.bleed += g;
                resist.mov += g;
                resist.debuff += g;
            }
            Some(l) => {
                return Err(ScenarioError::BadShape(format!("hero level {l} above 6")));
            }
            None => rep.approximated.push(format!(
                "{}: resolve level unknown, level-0 resistances used",
                def.id
            )),
        }
        // Trinkets: stat buffs for the whole battle and the max HP
        // multiplier; anything not resolved is reported.
        if h.trinkets.len() > 2 {
            return Err(ScenarioError::BadShape("more than 2 trinkets".into()));
        }
        let tr = c.trinket_effects(&h.class, h.trinkets.iter().map(String::as_str));
        rep.unsupported.extend(
            tr.unresolved
                .iter()
                .map(|u| format!("{}: trinket {u}", def.id)),
        );
        let max_hp = if tr.max_hp == 0.0 {
            a.hp
        } else {
            (f32::from(a.hp) * (1.0 + tr.max_hp))
                .round()
                .clamp(1.0, f32::from(i16::MAX)) as i16
        };
        s.class[i] = ci;
        s.max_hp[i] = max_hp;
        s.hp[i] = h.hp.unwrap_or(max_hp).clamp(0, max_hp);
        for d in &tr.deltas {
            sim::push_buff(
                &mut s,
                i,
                BuffInst {
                    stat: d.stat,
                    amount: d.amount,
                    rounds: crate::state::PERMANENT,
                    stress_above: d.stress_above.unwrap_or(i16::MIN),
                },
            );
        }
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
    let mut listed: Vec<u16> = Vec::new();
    for (i, id) in sc.monsters.iter().enumerate() {
        let m = c
            .monster(id)
            .ok_or_else(|| ScenarioError::UnknownMonster(id.clone()))?;
        let def = &c.monsters[m as usize];
        let hp = def
            .hp
            .ok_or_else(|| ScenarioError::MissingData(format!("{id}: hp")))?;
        if !listed.contains(&m) {
            listed.push(m);
            monster_reasons(c, m, "", &mut rep);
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
    // Everything that can enter the fight later: summons (transitively) are
    // checked like listed monsters; corpse classes need HP and pass the
    // record and battle-modifier checks (they never act, so skills, turns
    // and brain do not matter; review M-1).
    let mut seen = listed.clone();
    let mut todo = listed.clone();
    let mut max_summon_turns = 0u8;
    let mut corpses: Vec<u16> = Vec::new();
    let mut any_summon = false;
    while let Some(m) = todo.pop() {
        let def = &c.monsters[m as usize];
        let summons = skill_summons(c, def.skills[..def.n_skills as usize].iter().copied());
        for x in summons {
            any_summon = true;
            let xd = &c.monsters[x as usize];
            max_summon_turns = max_summon_turns.max(xd.turns_per_round);
            if xd.hp.is_none() {
                rep.unsupported
                    .push(format!("{}: summons {} without hp", def.id, xd.id));
            }
            // Summons are placed at the back; a unit that prefers the front
            // when it spawns may land elsewhere in the game [unverified].
            if xd.prefers_front {
                rep.unsupported.push(format!(
                    "summoned {}: wave_spawning .prefers_front (summon placement) not modelled",
                    xd.id
                ));
            }
            if !seen.contains(&x) {
                seen.push(x);
                todo.push(x);
                monster_reasons(c, x, "summoned ", &mut rep);
            }
        }
        if def.corpse != NONE16 {
            let cd = &c.monsters[def.corpse as usize];
            if cd.hp.is_none() {
                rep.unsupported
                    .push(format!("{}: corpse {} without hp", def.id, cd.id));
            }
            if !corpses.contains(&def.corpse) {
                corpses.push(def.corpse);
                rep.unsupported.extend(
                    cd.corpse_unsupported
                        .iter()
                        .map(|u| format!("corpse {}: {u}", cd.id)),
                );
                rep.approximated.extend(
                    cd.corpse_approximated
                        .iter()
                        .map(|u| format!("corpse {}: {u}", cd.id)),
                );
                // Corpses take bleed/blight (their class sets 0% resistance
                // in the data) but have no turns, and DoTs tick only at the
                // start of a unit's turn, so a DoT on a corpse never ticks
                // (review M-A). Whether and when the game ticks them is
                // unverified.
                rep.approximated.push(format!(
                    "corpse {}: bleed/blight on a corpse never ticks in the sim (corpses have no turns) [unverified]",
                    cd.id
                ));
            }
        }
    }
    // Summons that may take a corpse's rank (`can_be_summon_rank`) are not
    // modelled: the sim's summons need a free rank at the back.
    if any_summon {
        for &k in &corpses {
            if c.monsters[k as usize].summon_rank {
                rep.unsupported.push(format!(
                    "corpse {}: summons may take its rank (can_be_summon_rank), not modelled",
                    c.monsters[k as usize].id
                ));
            }
        }
    }
    // Life links: a link triggers only if a unit of the base family can be
    // in the fight (listed or summoned); otherwise it never matters.
    let fams: Vec<u16> = seen
        .iter()
        .map(|&m| c.monsters[m as usize].family)
        .collect();
    for &m in &seen {
        let def = &c.monsters[m as usize];
        if def.life_link == NONE16 || !fams.contains(&def.life_link) {
            continue;
        }
        let base = &c.families[def.life_link as usize];
        if c.rules.life_link {
            rep.approximated.push(format!(
                "{}: life link, removed when the last {base} dies [unverified]",
                def.id
            ));
        } else {
            rep.unsupported
                .push(format!("{}: life link to {base} (switch off)", def.id));
        }
    }
    // Initiative queue capacity: overflow would drop turns.
    let turns: usize = sc.heroes.len()
        + listed_turns(c, sc)
        + (SIDE - sc.monsters.len()) * usize::from(max_summon_turns);
    if turns > MAX_QUEUE {
        rep.unsupported.push(format!(
            "up to {turns} turns per round (queue holds {MAX_QUEUE})"
        ));
    }
    for k in &c.report.missing_rules {
        if !c.allowed_missing_rules.iter().any(|a| a == k) {
            rep.unsupported
                .push(format!("rules.json key {k} missing: its rule is off"));
        }
    }
    for k in &c.report.fallback_rules {
        rep.approximated
            .push(format!("rules.json key {k} missing: fallback number"));
    }
    rep.approximated.push(format!(
        "stress after a heart attack: {} [unverified]",
        c.rules.heart_attack_stress
    ));
    let max_rounds = sc.max_rounds.unwrap_or(c.rules.max_rounds);
    if max_rounds > MAX_ROUNDS_CAP {
        return Err(ScenarioError::BadShape(format!(
            "max_rounds {max_rounds} > {MAX_ROUNDS_CAP}"
        )));
    }
    s.max_rounds = max_rounds;
    s.retreat_allowed = sc.allow_retreat;
    s.torch = match sc.torch {
        None => TORCH_UNKNOWN,
        Some(t) if t <= TORCH_MAX => t,
        Some(t) => return Err(ScenarioError::BadShape(format!("torch {t} > {TORCH_MAX}"))),
    };
    // Light bands (`rules.json` `darkness.range_table`, review M-2).
    let r = &c.rules;
    if s.torch == TORCH_UNKNOWN {
        rep.approximated.push(
            "torch unknown: light-band modifiers (rules.json darkness.range_table) not applied"
                .into(),
        );
    } else if r.n_light_bands == 0 || r.light_band(s.torch).is_none() {
        rep.unsupported.push(format!(
            "torch {} known but rules.json darkness.range_table has no usable band ({:?})",
            s.torch, r.light_unmodelled
        ));
    } else {
        rep.approximated.push(
            "light bands from rules.json darkness.range_table: percent-point units [unverified], torch 0-100 [unverified]"
                .into(),
        );
        for u in r.light_unmodelled.iter().filter(|u| !u.is_empty()) {
            rep.approximated.push(format!("darkness.range_table: {u}"));
        }
    }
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

/// Turns per round of the listed monsters (unknown ids count 0; they are
/// errors earlier).
fn listed_turns(c: &Content, sc: &Scenario) -> usize {
    sc.monsters
        .iter()
        .filter_map(|id| c.monster(id))
        .map(|m| usize::from(c.monsters[m as usize].turns_per_round))
        .sum()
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

    /// Like [`CompiledScenario::spawn`] with a surprised side (the `surprise`
    /// module: a surprised party is shuffled and cannot retreat in round 1,
    /// surprised monsters act after every hero in round 1).
    pub fn spawn_surprised(
        &self,
        c: &Content,
        seed: Seed,
        surprise: crate::surprise::Surprise,
    ) -> BattleState {
        crate::surprise::spawn(c, &self.template, seed, surprise)
    }
}
