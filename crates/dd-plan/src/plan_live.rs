//! Live inputs for the planner (sprint-2 A9, planner.md 3.1 and 4): pure
//! conversion from what the live reader obtained into the `Option`-typed
//! inputs of the modules ([`WorldView`], [`TownInput`], [`PrepInput`]), plus
//! a report of everything that is unread, so the HUD can say why a plan is
//! "n/a".
//!
//! What this file is not: it reads no file, no save, no screen and no
//! process, has no click path, and does not depend on `dd-save` (planner.md
//! 2). The reader (a later `dd-app` change) fills the plain [`LiveRead`] and
//! [`PlanData`] structs below; this file only converts and reports.
//!
//! Rules kept here (CLAUDE.md 3):
//! - `None` in, `None` out. Nothing is defaulted, averaged or carried over
//!   from an earlier read. A value that was read but cannot be used (NaN, a
//!   negative gold amount, a duplicate hero id, a status prep cannot use) is
//!   also `None`, reported as [`Cause::Unusable`], never clamped.
//! - Where a module's input type has no `Option` (the hero list, the quirk
//!   book, the trinket book) the empty value stands for "unread" and the
//!   report says so; the modules refuse or skip on the world fields first
//!   (`roster_size`, `quests_on_offer`).
//! - Every field that can be unread has a stable [`UnreadField`] with a
//!   message key `plan-na-<name>` (catalog entries belong to dd-ui, not
//!   added here) and an English default text.
//!
//! What the live reader must fill (map to the existing dd-save views; every
//! "unverified" item stays `None` until it is verified):
//!
//! | Field | Where it comes from today |
//! |---|---|
//! | `wallet` | `EstateView::wallet()` entries (kind, amount); gold is kind `gold`, every other kind is a non-gold currency (heirlooms, and DLC or mod currencies such as blueprint, shard, memory, koban; the town module treats them all as heirloom kinds) |
//! | `roster[].class` | `HeroView::class_id()` |
//! | `roster[].stress` | `HeroView::stress()` (f32) |
//! | `roster[].equipped` | `HeroView::trinket_ids()` |
//! | `roster[].quirks` | `HeroView::quirks()` (`id`, `is_locked()`), diseases split out by the data tables |
//! | `roster[].level` | **not readable yet**: `resolve_xp()` exists but the level mapping is unverified (planner.md 4) |
//! | `roster[].status` | **not readable yet**: `HeroView::status()` raw codes are not mapped to [`HeroStatus`] (unverified) |
//! | `roster[].skill_launch_masks` | combat skill ids from the save joined to class data (not wired yet) |
//! | `trinket_stash` | `EstateView::trinket_ids()` |
//! | `purchased_upgrades` | `UpgradesView::is_purchased` (ids are hashed; name list needed) |
//! | `week`, `hero_deaths` | not located in the save yet (E-CLK, unverified) |
//! | `quests`, `selection`, `recruit_offers`, `buildings` | screen lists; `persist.quest`/`persist.town` contents are undecoded |
//! | `torch` | `RaidView::torchlight()` (lags the screen) |
//! | `food`, `camp_points`, `map_rooms_known`, `raid_active` | `RaidView::inventory()`, `camp().camping_skill_points()`, `MapView`, raid presence |
//!
//! No `dd-app` change is made here. The proposed advice-only hook (in the
//! PR) is: build [`LiveRead`] from the already-open views in the advice
//! loop, call [`build`], and hand the result and [`router::dispatch`] to the
//! HUD model; no click is ever produced from it.
//!
//! [`router::dispatch`]: crate::router::dispatch

use std::collections::{BTreeMap, BTreeSet};

use dd_data::outofcombat::OocDomain;

use crate::campaign::{Clock, Mode};
use crate::economy::{CostBracket, UpgradeOffer, UpgradeTree};
use crate::party::{HeroInfo, LevelBracket, QuestInfo, TrinketBook};
use crate::prep::{PrepInput, Selection};
use crate::provision::{LengthProfile, ProvisionPolicy, QuestLength, Shop};
use crate::quirks::{HeroQuirk, QuirkBook, QuirkRules};
use crate::town::{Building, HeroStatus, RecruitOffer, TownHero, TownInput};
use crate::{ModuleId, WorldView};

/// Reader garbage guard for stress, [unverified] and not a game rule: a
/// finite stress above this is treated as a broken read
/// ([`Cause::Unusable`]), never clamped.
pub const STRESS_PLAUSIBLE_MAX: f32 = 1000.0;

/// Where a missing value has to come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// A save view (spare slot only, rule 1).
    Save,
    /// The screen reader.
    Screen,
    /// Installed game data through `dd-data`.
    GameData,
    /// The campaign plan or a recorded decision (caller data).
    CampaignPlan,
}

/// Why a value is missing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cause {
    /// The reader did not obtain it.
    NotRead,
    /// It was read but cannot be used as it is (NaN, negative, duplicate
    /// id, an unusable status, a requirement without a recorded decision).
    Unusable,
}

/// Every input that can be unread. The `match` in [`UnreadField::meta`] is
/// exhaustive on purpose: a new field needs a name, a reason and its
/// consumers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum UnreadField {
    /// Difficulty mode.
    Mode,
    /// Week counter.
    Week,
    /// Hero-death counter.
    HeroDeaths,
    /// Gold in the estate wallet.
    Gold,
    /// Non-gold currencies in the estate wallet (heirlooms, and any DLC or
    /// mod currency kind the save lists).
    NonGoldCurrencies,
    /// Roster size limit.
    RosterCap,
    /// The hero list.
    Roster,
    /// A hero's class.
    HeroClass,
    /// A hero's level.
    HeroLevel,
    /// A hero's availability.
    HeroStatus,
    /// A hero's stress.
    HeroStress,
    /// A hero's equipped trinkets.
    HeroEquipped,
    /// A hero's combat-skill launch ranks.
    HeroSkills,
    /// A hero's town price bracket.
    HeroBracket,
    /// A hero's worth to the campaign plan.
    HeroWorth,
    /// A hero's diseases.
    HeroDiseases,
    /// A hero's quirks.
    HeroQuirks,
    /// Whether a hero's quirk is locked.
    HeroQuirkLock,
    /// Stash trinkets.
    TrinketStash,
    /// Quests on offer.
    Quests,
    /// A quest's length.
    QuestLength,
    /// A quest's level bracket.
    QuestBracket,
    /// A quest's required trinket classes.
    QuestTrinketRequirement,
    /// A quest's worth.
    QuestValue,
    /// Current prep selection.
    Selection,
    /// Purchased town upgrades.
    PurchasedUpgrades,
    /// The upgrade table.
    UpgradeOffers,
    /// Recruits on offer.
    RecruitOffers,
    /// Treatment buildings and their slots.
    Buildings,
    /// Quirk table.
    QuirkBook,
    /// Quirk rule numbers.
    QuirkRules,
    /// Trinket table.
    TrinketBook,
    /// Provisioning shop.
    Shop,
    /// Provisioning policy.
    ProvisionPolicy,
    /// Expedition profiles per length.
    LengthProfiles,
    /// Which data domains are loaded.
    DataLoaded,
    /// Whether a raid is under way.
    RaidActive,
    /// Torchlight.
    Torch,
    /// Food count.
    Food,
    /// Camping skill points.
    CampPoints,
    /// Decoded rooms of the dungeon map.
    MapRooms,
}

/// Static facts about one [`UnreadField`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Meta {
    /// Stable snake-case name (logs).
    pub name: &'static str,
    /// Message key for the HUD catalog.
    pub key: &'static str,
    /// English default text of the reason.
    pub reason: &'static str,
    /// Where it has to come from.
    pub source: Source,
    /// Modules that cannot answer without it.
    pub modules: &'static [ModuleId],
}

const T: ModuleId = ModuleId::Town;
const P: ModuleId = ModuleId::Prep;
const D: ModuleId = ModuleId::Dungeon;
const C: ModuleId = ModuleId::Camp;
const K: ModuleId = ModuleId::Campaign;

const fn m(
    name: &'static str,
    key: &'static str,
    reason: &'static str,
    source: Source,
    modules: &'static [ModuleId],
) -> Meta {
    Meta {
        name,
        key,
        reason,
        source,
        modules,
    }
}

impl UnreadField {
    /// Every field, for exhaustive tests.
    pub const ALL: &'static [UnreadField] = &[
        UnreadField::Mode,
        UnreadField::Week,
        UnreadField::HeroDeaths,
        UnreadField::Gold,
        UnreadField::NonGoldCurrencies,
        UnreadField::RosterCap,
        UnreadField::Roster,
        UnreadField::HeroClass,
        UnreadField::HeroLevel,
        UnreadField::HeroStatus,
        UnreadField::HeroStress,
        UnreadField::HeroEquipped,
        UnreadField::HeroSkills,
        UnreadField::HeroBracket,
        UnreadField::HeroWorth,
        UnreadField::HeroDiseases,
        UnreadField::HeroQuirks,
        UnreadField::HeroQuirkLock,
        UnreadField::TrinketStash,
        UnreadField::Quests,
        UnreadField::QuestLength,
        UnreadField::QuestBracket,
        UnreadField::QuestTrinketRequirement,
        UnreadField::QuestValue,
        UnreadField::Selection,
        UnreadField::PurchasedUpgrades,
        UnreadField::UpgradeOffers,
        UnreadField::RecruitOffers,
        UnreadField::Buildings,
        UnreadField::QuirkBook,
        UnreadField::QuirkRules,
        UnreadField::TrinketBook,
        UnreadField::Shop,
        UnreadField::ProvisionPolicy,
        UnreadField::LengthProfiles,
        UnreadField::DataLoaded,
        UnreadField::RaidActive,
        UnreadField::Torch,
        UnreadField::Food,
        UnreadField::CampPoints,
        UnreadField::MapRooms,
    ];

    /// Name, message key, reason, source and consumers.
    #[rustfmt::skip]
    pub fn meta(self) -> Meta {
        use Source::{CampaignPlan as Cp, GameData as Gd, Save as Sv, Screen as Sc};
        match self {
            UnreadField::Mode => m("mode", "plan-na-mode", "difficulty mode not read", Sv, &[P, K]),
            UnreadField::Week => m("week", "plan-na-week", "week counter not read", Sv, &[K]),
            UnreadField::HeroDeaths => m("hero_deaths", "plan-na-hero-deaths", "hero-death counter not read", Sv, &[K]),
            UnreadField::Gold => m("gold", "plan-na-gold", "gold not read", Sv, &[T, P]),
            UnreadField::NonGoldCurrencies => m("non_gold_currencies", "plan-na-non-gold-currencies", "non-gold currencies not read", Sv, &[T]),
            UnreadField::RosterCap => m("roster_cap", "plan-na-roster-cap", "roster size limit not known", Gd, &[T]),
            UnreadField::Roster => m("roster", "plan-na-roster", "hero roster not read", Sv, &[T, P]),
            UnreadField::HeroClass => m("hero_class", "plan-na-hero-class", "a hero's class not read", Sv, &[P]),
            UnreadField::HeroLevel => m("hero_level", "plan-na-hero-level", "a hero's level not read (resolve-to-level mapping unverified)", Sv, &[P]),
            UnreadField::HeroStatus => m("hero_status", "plan-na-hero-status", "a hero's availability not read", Sv, &[T, P]),
            UnreadField::HeroStress => m("hero_stress", "plan-na-hero-stress", "a hero's stress not read", Sv, &[T, P]),
            UnreadField::HeroEquipped => m("hero_equipped", "plan-na-hero-equipped", "a hero's trinkets not read", Sv, &[P]),
            UnreadField::HeroSkills => m("hero_skills", "plan-na-hero-skills", "a hero's combat skills not read", Sv, &[P]),
            UnreadField::HeroBracket => m("hero_bracket", "plan-na-hero-bracket", "a hero's price bracket not known", Gd, &[T]),
            UnreadField::HeroWorth => m("hero_worth", "plan-na-hero-worth", "a hero's worth to the plan not set", Cp, &[T]),
            UnreadField::HeroDiseases => m("hero_diseases", "plan-na-hero-diseases", "a hero's diseases not read", Sv, &[T]),
            UnreadField::HeroQuirks => m("hero_quirks", "plan-na-hero-quirks", "a hero's quirks not read", Sv, &[T]),
            UnreadField::HeroQuirkLock => m("hero_quirk_lock", "plan-na-hero-quirk-lock", "a quirk's lock state not read", Sv, &[T]),
            UnreadField::TrinketStash => m("trinket_stash", "plan-na-trinket-stash", "stash trinkets not read", Sv, &[P]),
            UnreadField::Quests => m("quests", "plan-na-quests", "quests on offer not read", Sc, &[P]),
            UnreadField::QuestLength => m("quest_length", "plan-na-quest-length", "a quest's length not read", Sc, &[P]),
            UnreadField::QuestBracket => m("quest_bracket", "plan-na-quest-bracket", "a quest's level bracket not known", Gd, &[P]),
            UnreadField::QuestTrinketRequirement => m("quest_trinket_requirement", "plan-na-quest-trinket-requirement", "a quest's trinket-class requirement not known", Gd, &[P]),
            UnreadField::QuestValue => m("quest_value", "plan-na-quest-value", "a quest's worth to the plan not set", Cp, &[P]),
            UnreadField::Selection => m("selection", "plan-na-selection", "prep selection not read", Sc, &[P]),
            UnreadField::PurchasedUpgrades => m("purchased_upgrades", "plan-na-purchased-upgrades", "purchased upgrades not read", Sv, &[T]),
            UnreadField::UpgradeOffers => m("upgrade_offers", "plan-na-upgrade-offers", "upgrade table not loaded", Gd, &[T]),
            UnreadField::RecruitOffers => m("recruit_offers", "plan-na-recruit-offers", "recruits on offer not read", Sc, &[T]),
            UnreadField::Buildings => m("buildings", "plan-na-buildings", "treatment buildings not read", Sc, &[T]),
            UnreadField::QuirkBook => m("quirk_book", "plan-na-quirk-book", "quirk table not loaded", Gd, &[T]),
            UnreadField::QuirkRules => m("quirk_rules", "plan-na-quirk-rules", "quirk rules not set", Cp, &[T]),
            UnreadField::TrinketBook => m("trinket_book", "plan-na-trinket-book", "trinket table not loaded", Gd, &[P]),
            UnreadField::Shop => m("shop", "plan-na-shop", "provisioning shop not read", Sc, &[P]),
            UnreadField::ProvisionPolicy => m("provision_policy", "plan-na-provision-policy", "provisioning policy not set", Cp, &[P]),
            UnreadField::LengthProfiles => m("length_profiles", "plan-na-length-profiles", "expedition profiles not set", Cp, &[P]),
            UnreadField::DataLoaded => m("data_loaded", "plan-na-data-loaded", "loaded data tables not known", Gd, &[T, P, D, C, K]),
            UnreadField::RaidActive => m("raid_active", "plan-na-raid-active", "whether a raid is under way not read", Sv, &[D, C]),
            UnreadField::Torch => m("torch", "plan-na-torch", "torchlight not read", Sv, &[D]),
            UnreadField::Food => m("food", "plan-na-food", "food count not read", Sv, &[C]),
            UnreadField::CampPoints => m("camp_points", "plan-na-camp-points", "camping skill points not read", Sv, &[C]),
            UnreadField::MapRooms => m("map_rooms", "plan-na-map-rooms", "dungeon map rooms not decoded", Sv, &[D]),
        }
    }
}

/// One unread input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unread {
    /// Which input.
    pub field: UnreadField,
    /// Hero, quest or other id the value belongs to, when per item.
    pub subject: Option<String>,
    /// Not read, or read but unusable.
    pub cause: Cause,
}

/// Everything that is unread after a conversion. Deterministic order (first
/// occurrence), no duplicates.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UnreadReport {
    entries: Vec<Unread>,
}

impl UnreadReport {
    /// All entries.
    pub fn entries(&self) -> &[Unread] {
        &self.entries
    }

    /// Nothing is unread.
    pub fn is_complete(&self) -> bool {
        self.entries.is_empty()
    }

    /// The entries `module` cannot answer without: the reasons its plan is
    /// "n/a" (each has [`Meta::reason`] and [`Meta::key`] through
    /// [`UnreadField::meta`]).
    pub fn reasons_for(&self, module: ModuleId) -> Vec<&Unread> {
        self.entries
            .iter()
            .filter(|u| u.field.meta().modules.contains(&module))
            .collect()
    }

    /// Whether `field` is reported (for any subject).
    pub fn has(&self, field: UnreadField) -> bool {
        self.entries.iter().any(|u| u.field == field)
    }

    fn add(&mut self, field: UnreadField, subject: Option<&str>, cause: Cause) {
        let u = Unread {
            field,
            subject: subject.map(str::to_owned),
            cause,
        };
        if !self.entries.contains(&u) {
            self.entries.push(u);
        }
    }
}

/// One wallet entry as the save has it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WalletRead {
    /// Currency kind (`gold`, heirloom kinds).
    pub kind: Option<String>,
    /// Amount.
    pub amount: Option<i32>,
}

/// A hero quirk as the save has it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct QuirkRead {
    /// Quirk id.
    pub id: String,
    /// Locked, if read.
    pub locked: Option<bool>,
}

/// One roster hero as the live reader obtained it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct HeroRead {
    /// Stable hero id (save guid as text).
    pub id: String,
    /// Class id.
    pub class: Option<String>,
    /// Resolve level; the reader fills it only from a verified mapping.
    pub level: Option<u8>,
    /// Availability; the reader fills it only from a verified code mapping.
    pub status: Option<HeroStatus>,
    /// Stress as the save stores it (float).
    pub stress: Option<f32>,
    /// Equipped trinket ids.
    pub equipped: Option<Vec<String>>,
    /// Launch masks of the equipped combat skills.
    pub skill_launch_masks: Option<Vec<u8>>,
    /// Town price bracket (from game data and the hero's level).
    pub bracket: Option<CostBracket>,
    /// Worth to the campaign plan.
    pub worth: Option<f64>,
    /// Disease ids; `Some(vec![])` only when the quirk list was read and
    /// holds none.
    pub diseases: Option<Vec<String>>,
    /// Quirks with lock state.
    pub quirks: Option<Vec<QuirkRead>>,
}

/// One quest on offer as the live reader obtained it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct QuestRead {
    /// Quest id.
    pub id: String,
    /// Expedition length.
    pub length: Option<QuestLength>,
    /// Accepted hero levels.
    pub bracket: Option<LevelBracket>,
    /// Required trinket classes. `Some(vec![])` ("none required") is only
    /// accepted when [`PlanData::empty_trinket_requirement_source`] names the
    /// recorded decision that says so (party.rs rule).
    pub required_trinket_classes: Option<Vec<String>>,
    /// Worth to the campaign plan.
    pub value: Option<f64>,
}

/// Everything the live reader obtained from the save and the screen. Every
/// `Option` is "not read".
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LiveRead {
    /// Difficulty mode.
    pub mode: Option<Mode>,
    /// Week counter.
    pub week: Option<i32>,
    /// Heroes lost in the campaign.
    pub hero_deaths: Option<i32>,
    /// Estate wallet entries.
    pub wallet: Option<Vec<WalletRead>>,
    /// The roster.
    pub roster: Option<Vec<HeroRead>>,
    /// Unequipped trinkets in the stash.
    pub trinket_stash: Option<Vec<String>>,
    /// Purchased upgrade ids.
    pub purchased_upgrades: Option<BTreeSet<String>>,
    /// Quests on offer.
    pub quests: Option<Vec<QuestRead>>,
    /// Current prep selection.
    pub selection: Option<Selection>,
    /// Recruits on offer.
    pub recruit_offers: Option<Vec<RecruitOffer>>,
    /// Treatment buildings.
    pub buildings: Option<Vec<Building>>,
    /// Whether a raid is under way.
    pub raid_active: Option<bool>,
    /// Torchlight as the save stores it (float).
    pub torch: Option<f32>,
    /// Food items.
    pub food: Option<i32>,
    /// Camping skill points left.
    pub camp_points: Option<i32>,
    /// Decoded rooms of the dungeon map.
    pub map_rooms_known: Option<i32>,
}

/// Tables and numbers that do not come from the live game but from the
/// install or the campaign plan. Every `Option` is "not loaded / not set".
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PlanData {
    /// Which data domains are loaded.
    pub data_loaded: Option<BTreeSet<OocDomain>>,
    /// Upgrade table.
    pub upgrade_offers: Option<Vec<UpgradeOffer>>,
    /// Quirk table.
    pub quirk_book: Option<QuirkBook>,
    /// Quirk rule numbers.
    pub quirk_rules: Option<QuirkRules>,
    /// Roster size limit.
    pub roster_cap: Option<u32>,
    /// Trinket table.
    pub trinket_book: Option<TrinketBook>,
    /// Provisioning shop.
    pub shop: Option<Shop>,
    /// Provisioning policy.
    pub policy: Option<ProvisionPolicy>,
    /// Expedition profile per length.
    pub profiles: Option<BTreeMap<QuestLength, LengthProfile>>,
    /// Decision-log id (`D-` and a number, for example `D-072`) that sources
    /// "quests carry no trinket-class requirement". `None`, empty or any
    /// other text: an empty requirement list is not accepted.
    pub empty_trinket_requirement_source: Option<&'static str>,
}

/// The converted inputs and what is missing.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LiveInputs {
    /// Snapshot for every module.
    pub world: WorldView,
    /// `town` input.
    pub town: TownInput,
    /// `prep` input.
    pub prep: PrepInput,
    /// Every unread input.
    pub report: UnreadReport,
}

/// Converts everything and reports what is unread.
pub fn build(read: &LiveRead, data: &PlanData) -> LiveInputs {
    let mut report = UnreadReport::default();
    let world = world_view(read, data, &mut report);
    let town = town_input(read, data, &mut report);
    let prep = prep_input(read, data, &mut report);
    LiveInputs {
        world,
        town,
        prep,
        report,
    }
}

/// `Some` only for a non-negative save integer.
fn non_negative(v: Option<i32>, field: UnreadField, report: &mut UnreadReport) -> Option<u32> {
    match v {
        None => {
            report.add(field, None, Cause::NotRead);
            None
        }
        Some(n) => match u32::try_from(n) {
            Ok(n) => Some(n),
            Err(_) => {
                report.add(field, None, Cause::Unusable);
                None
            }
        },
    }
}

fn some_or_report<T: Clone>(
    v: &Option<T>,
    field: UnreadField,
    report: &mut UnreadReport,
) -> Option<T> {
    if v.is_none() {
        report.add(field, None, Cause::NotRead);
    }
    v.clone()
}

/// Gold and non-gold currencies from the wallet entries (each `None` is
/// reported).
///
/// Gold needs exactly one `gold` entry with a non-negative amount. Non-gold
/// currencies are every other kind (heirlooms, and DLC or mod currencies:
/// blueprint, shard, memory, koban); any entry without kind or amount, a
/// negative amount, a repeated kind, or no non-gold entry at all makes the
/// whole map unread. Absence of a kind is not proven to mean zero. The town
/// module reads a kind the map does not list as "none held" (economy.rs);
/// that direction only ever refuses a purchase, it never enables one, so it
/// is the safe side of the gap.
fn wallet(
    entries: &Option<Vec<WalletRead>>,
    report: &mut UnreadReport,
) -> (Option<u64>, Option<BTreeMap<String, u64>>) {
    let Some(entries) = entries else {
        report.add(UnreadField::Gold, None, Cause::NotRead);
        report.add(UnreadField::NonGoldCurrencies, None, Cause::NotRead);
        return (None, None);
    };
    let mut gold: Option<u64> = None;
    let mut gold_seen = 0usize;
    let mut gold_cause: Option<Cause> = None;
    let mut heirlooms: BTreeMap<String, u64> = BTreeMap::new();
    let mut heirlooms_cause: Option<Cause> = None;
    for e in entries {
        match (&e.kind, e.amount) {
            (None, _) => {
                // Cannot tell whose amount this is: neither total is safe.
                gold_cause = Some(Cause::Unusable);
                heirlooms_cause = Some(Cause::Unusable);
            }
            (Some(k), amount) if k == "gold" => {
                gold_seen += 1;
                match amount.map(u64::try_from) {
                    Some(Ok(a)) => gold = Some(a),
                    Some(Err(_)) => gold_cause = Some(Cause::Unusable),
                    None => {
                        gold_cause.get_or_insert(Cause::NotRead);
                    }
                }
            }
            (Some(k), amount) => match amount.map(u64::try_from) {
                Some(Ok(a)) => {
                    if heirlooms.insert(k.clone(), a).is_some() {
                        heirlooms_cause = Some(Cause::Unusable);
                    }
                }
                Some(Err(_)) => heirlooms_cause = Some(Cause::Unusable),
                None => {
                    heirlooms_cause.get_or_insert(Cause::NotRead);
                }
            },
        }
    }
    if gold_seen > 1 {
        gold_cause = Some(Cause::Unusable);
    } else if gold_seen == 0 {
        gold_cause.get_or_insert(Cause::NotRead);
    }
    let gold = match gold_cause {
        None => gold,
        Some(cause) => {
            report.add(UnreadField::Gold, None, cause);
            None
        }
    };
    if heirlooms.is_empty() {
        heirlooms_cause.get_or_insert(Cause::NotRead);
    }
    let heirlooms = match heirlooms_cause {
        None => Some(heirlooms),
        Some(cause) => {
            report.add(UnreadField::NonGoldCurrencies, None, cause);
            None
        }
    };
    (gold, heirlooms)
}

/// Torch 0..=100 from the save float; whole values only.
fn torch(v: Option<f32>, report: &mut UnreadReport) -> Option<u8> {
    match v {
        None => {
            report.add(UnreadField::Torch, None, Cause::NotRead);
            None
        }
        // A fraction (75.5) is not a whole torch value; rounding it could
        // cross a threshold, so it is unusable, not rounded.
        Some(t) if t.is_finite() && t.fract() == 0.0 && (0.0..=100.0).contains(&t) => Some(t as u8),
        Some(_) => {
            report.add(UnreadField::Torch, None, Cause::Unusable);
            None
        }
    }
}

/// `true` when hero ids are unique and non-empty.
fn ids_unique<'a>(ids: impl Iterator<Item = &'a str>) -> bool {
    let mut seen = BTreeSet::new();
    ids.into_iter().all(|id| !id.is_empty() && seen.insert(id))
}

/// The roster if it is usable (read, unique non-empty ids), reporting
/// otherwise. Reported once per call site through the report's dedupe.
fn usable_roster<'a>(read: &'a LiveRead, report: &mut UnreadReport) -> Option<&'a [HeroRead]> {
    match &read.roster {
        None => {
            report.add(UnreadField::Roster, None, Cause::NotRead);
            None
        }
        Some(r)
            if ids_unique(r.iter().map(|h| h.id.as_str())) && u32::try_from(r.len()).is_ok() =>
        {
            Some(r)
        }
        Some(_) => {
            report.add(UnreadField::Roster, None, Cause::Unusable);
            None
        }
    }
}

fn usable_quests<'a>(read: &'a LiveRead, report: &mut UnreadReport) -> Option<&'a [QuestRead]> {
    match &read.quests {
        None => {
            report.add(UnreadField::Quests, None, Cause::NotRead);
            None
        }
        Some(q) if ids_unique(q.iter().map(|q| q.id.as_str())) => Some(q),
        Some(_) => {
            report.add(UnreadField::Quests, None, Cause::Unusable);
            None
        }
    }
}

/// Stress as whole points; finite, whole, non-negative and within the guard
/// only.
fn stress(h: &HeroRead, report: &mut UnreadReport) -> Option<u16> {
    match h.stress {
        None => {
            report.add(UnreadField::HeroStress, Some(&h.id), Cause::NotRead);
            None
        }
        // A fraction is unusable, never rounded (99.5 -> 100 would cross a
        // threshold).
        Some(s)
            if s.is_finite() && s.fract() == 0.0 && (0.0..=STRESS_PLAUSIBLE_MAX).contains(&s) =>
        {
            Some(s as u16)
        }
        Some(_) => {
            report.add(UnreadField::HeroStress, Some(&h.id), Cause::Unusable);
            None
        }
    }
}

fn finite(
    v: Option<f64>,
    field: UnreadField,
    subject: &str,
    report: &mut UnreadReport,
) -> Option<f64> {
    match v {
        None => {
            report.add(field, Some(subject), Cause::NotRead);
            None
        }
        Some(x) if x.is_finite() => Some(x),
        Some(_) => {
            report.add(field, Some(subject), Cause::Unusable);
            None
        }
    }
}

fn hero_field<T: Clone>(
    v: &Option<T>,
    field: UnreadField,
    h: &HeroRead,
    report: &mut UnreadReport,
) -> Option<T> {
    if v.is_none() {
        report.add(field, Some(&h.id), Cause::NotRead);
    }
    v.clone()
}

/// The world snapshot. `roster_size` is the hero count only when the roster
/// is usable; `quests_on_offer` only when the quest list is.
pub fn world_view(read: &LiveRead, data: &PlanData, report: &mut UnreadReport) -> WorldView {
    let (gold, _) = wallet(&read.wallet, report);
    let roster_size = usable_roster(read, report).map(|r| r.len() as u32);
    let quests_on_offer =
        usable_quests(read, report).map(|q| q.iter().map(|q| q.id.clone()).collect());
    WorldView {
        mode: some_or_report(&read.mode, UnreadField::Mode, report),
        clock: Clock {
            week: non_negative(read.week, UnreadField::Week, report),
            hero_deaths: non_negative(read.hero_deaths, UnreadField::HeroDeaths, report),
        },
        gold,
        roster_size,
        quests_on_offer,
        raid_active: some_or_report(&read.raid_active, UnreadField::RaidActive, report),
        map_rooms_known: non_negative(read.map_rooms_known, UnreadField::MapRooms, report),
        torch: torch(read.torch, report),
        food: non_negative(read.food, UnreadField::Food, report),
        camp_points: non_negative(read.camp_points, UnreadField::CampPoints, report),
        data_loaded: some_or_report(&data.data_loaded, UnreadField::DataLoaded, report),
    }
}

/// The `town` input. An unreadable roster gives an empty hero list and a
/// `Roster` entry (the module then stops on `roster_size`).
pub fn town_input(read: &LiveRead, data: &PlanData, report: &mut UnreadReport) -> TownInput {
    let heroes = usable_roster(read, report)
        .unwrap_or(&[])
        .iter()
        .map(|h| town_hero(h, report))
        .collect();
    let (_, heirlooms) = wallet(&read.wallet, report);
    let purchased = some_or_report(
        &read.purchased_upgrades,
        UnreadField::PurchasedUpgrades,
        report,
    );
    let offers = some_or_report(&data.upgrade_offers, UnreadField::UpgradeOffers, report);
    let tree = match (offers, purchased) {
        (Some(offers), Some(purchased)) => Some(UpgradeTree { offers, purchased }),
        _ => None,
    };
    let quirk_book = match &data.quirk_book {
        Some(b) => b.clone(),
        None => {
            report.add(UnreadField::QuirkBook, None, Cause::NotRead);
            QuirkBook::new()
        }
    };
    TownInput {
        heroes,
        buildings: some_or_report(&read.buildings, UnreadField::Buildings, report),
        tree,
        offers: some_or_report(&read.recruit_offers, UnreadField::RecruitOffers, report),
        quirk_book,
        quirk_rules: some_or_report(&data.quirk_rules, UnreadField::QuirkRules, report),
        heirlooms,
        roster_cap: some_or_report(&data.roster_cap, UnreadField::RosterCap, report),
    }
}

fn town_hero(h: &HeroRead, report: &mut UnreadReport) -> TownHero {
    let quirks = hero_field(&h.quirks, UnreadField::HeroQuirks, h, report).map(|qs| {
        if qs.iter().any(|q| q.locked.is_none()) {
            report.add(UnreadField::HeroQuirkLock, Some(&h.id), Cause::NotRead);
        }
        qs.into_iter()
            .map(|q| HeroQuirk {
                id: q.id,
                locked: q.locked,
            })
            .collect()
    });
    TownHero {
        id: h.id.clone(),
        status: hero_field(&h.status, UnreadField::HeroStatus, h, report),
        bracket: hero_field(&h.bracket, UnreadField::HeroBracket, h, report),
        stress: stress(h, report),
        worth: finite(h.worth, UnreadField::HeroWorth, &h.id, report),
        diseases: hero_field(&h.diseases, UnreadField::HeroDiseases, h, report),
        quirks,
    }
}

/// The `prep` input. An unreadable roster or quest list gives an empty list
/// and a `Roster` / `Quests` entry (the module then stops on `roster_size`
/// or `quests_on_offer`).
pub fn prep_input(read: &LiveRead, data: &PlanData, report: &mut UnreadReport) -> PrepInput {
    let heroes = usable_roster(read, report)
        .unwrap_or(&[])
        .iter()
        .map(|h| prep_hero(h, report))
        .collect();
    let quests = usable_quests(read, report)
        .unwrap_or(&[])
        .iter()
        .map(|q| prep_quest(q, data, report))
        .collect();
    let book = match &data.trinket_book {
        Some(b) => b.clone(),
        None => {
            report.add(UnreadField::TrinketBook, None, Cause::NotRead);
            TrinketBook::new()
        }
    };
    PrepInput {
        heroes,
        quests,
        book,
        trinket_stash: some_or_report(&read.trinket_stash, UnreadField::TrinketStash, report),
        shop: some_or_report(&data.shop, UnreadField::Shop, report),
        policy: some_or_report(&data.policy, UnreadField::ProvisionPolicy, report),
        profiles: some_or_report(&data.profiles, UnreadField::LengthProfiles, report),
        selection: some_or_report(&read.selection, UnreadField::Selection, report),
    }
}

fn prep_hero(h: &HeroRead, report: &mut UnreadReport) -> HeroInfo {
    // Only `Idle` and `InTreatment` are decided by `in_treatment`: a hero
    // that is away or on an expedition is unavailable for a reason the prep
    // input cannot state, so the field stays `None` (fail closed) instead of
    // calling such a hero available.
    let in_treatment = match h.status {
        None => {
            report.add(UnreadField::HeroStatus, Some(&h.id), Cause::NotRead);
            None
        }
        Some(HeroStatus::Idle) => Some(false),
        Some(HeroStatus::InTreatment) => Some(true),
        Some(HeroStatus::Away | HeroStatus::OnExpedition) => {
            report.add(UnreadField::HeroStatus, Some(&h.id), Cause::Unusable);
            None
        }
    };
    HeroInfo {
        id: h.id.clone(),
        class: hero_field(&h.class, UnreadField::HeroClass, h, report),
        level: hero_field(&h.level, UnreadField::HeroLevel, h, report),
        in_treatment,
        stress: stress(h, report),
        equipped: hero_field(&h.equipped, UnreadField::HeroEquipped, h, report),
        skill_launch_masks: hero_field(&h.skill_launch_masks, UnreadField::HeroSkills, h, report),
    }
}

/// A recorded decision id: `D-` followed by a digit (for example `D-072`).
/// Empty or arbitrary text does not source anything.
fn decision_id_ok(src: Option<&str>) -> bool {
    src.and_then(|s| s.strip_prefix("D-"))
        .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()))
}

fn prep_quest(q: &QuestRead, data: &PlanData, report: &mut UnreadReport) -> QuestInfo {
    let required = match &q.required_trinket_classes {
        None => {
            report.add(
                UnreadField::QuestTrinketRequirement,
                Some(&q.id),
                Cause::NotRead,
            );
            None
        }
        Some(c) if c.is_empty() && !decision_id_ok(data.empty_trinket_requirement_source) => {
            report.add(
                UnreadField::QuestTrinketRequirement,
                Some(&q.id),
                Cause::Unusable,
            );
            None
        }
        Some(c) => Some(c.clone()),
    };
    for (field, unread) in [
        (UnreadField::QuestLength, q.length.is_none()),
        (UnreadField::QuestBracket, q.bracket.is_none()),
    ] {
        if unread {
            report.add(field, Some(&q.id), Cause::NotRead);
        }
    }
    QuestInfo {
        id: q.id.clone(),
        length: q.length,
        bracket: q.bracket,
        required_trinket_classes: required,
        value: finite(q.value, UnreadField::QuestValue, &q.id, report),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::economy::Cost;
    use crate::party::TrinketFact;
    use crate::provision::fixtures as pf;
    use crate::quirks::QuirkInfo;

    fn hero(id: &str) -> HeroRead {
        HeroRead {
            id: id.into(),
            class: Some("crusader".into()),
            level: Some(2),
            status: Some(HeroStatus::Idle),
            stress: Some(20.0),
            equipped: Some(vec!["ring".into()]),
            skill_launch_masks: Some(vec![0b0011, 0b1100]),
            bracket: Some(CostBracket::Apprentice),
            worth: Some(1.0),
            diseases: Some(vec![]),
            quirks: Some(vec![QuirkRead {
                id: "kleptomaniac".into(),
                locked: Some(false),
            }]),
        }
    }

    fn quest(id: &str) -> QuestRead {
        QuestRead {
            id: id.into(),
            length: Some(QuestLength::Short),
            bracket: Some(LevelBracket {
                min_level: 0,
                max_level: 2,
            }),
            required_trinket_classes: Some(vec!["crusader".into()]),
            value: Some(1.0),
        }
    }

    /// Everything read and usable: the report is empty.
    fn full_read() -> LiveRead {
        LiveRead {
            mode: Some(Mode::Stygian),
            week: Some(4),
            hero_deaths: Some(1),
            wallet: Some(vec![
                WalletRead {
                    kind: Some("gold".into()),
                    amount: Some(1500),
                },
                WalletRead {
                    kind: Some("bust".into()),
                    amount: Some(3),
                },
            ]),
            roster: Some(vec![hero("1"), hero("2")]),
            trinket_stash: Some(vec!["ring".into()]),
            purchased_upgrades: Some(BTreeSet::from(["a".to_string()])),
            quests: Some(vec![quest("q1"), quest("q2")]),
            selection: Some(Selection::default()),
            recruit_offers: Some(vec![]),
            buildings: Some(vec![]),
            raid_active: Some(false),
            torch: Some(75.0),
            food: Some(8),
            camp_points: Some(12),
            map_rooms_known: Some(5),
        }
    }

    fn full_data() -> PlanData {
        PlanData {
            data_loaded: Some(BTreeSet::from([OocDomain::Campaign])),
            upgrade_offers: Some(vec![UpgradeOffer {
                id: "a".into(),
                building: "abbey".into(),
                cost: Some(Cost::default()),
                value: Some(1.0),
                requires: Some(vec![]),
            }]),
            quirk_book: Some(QuirkBook::from([(
                "kleptomaniac".to_string(),
                QuirkInfo {
                    positive: Some(false),
                    value: Some(-0.1),
                },
            )])),
            quirk_rules: Some(QuirkRules::wiki_unverified()),
            roster_cap: Some(14),
            trinket_book: Some(TrinketBook::from([(
                "ring".to_string(),
                TrinketFact::default(),
            )])),
            shop: Some(pf::shop()),
            policy: Some(pf::policy()),
            profiles: Some(pf::profiles()),
            empty_trinket_requirement_source: None,
        }
    }

    #[test]
    fn full_read_is_complete() {
        let out = build(&full_read(), &full_data());
        assert_eq!(out.report, UnreadReport::default(), "{:?}", out.report);
        assert!(out.report.is_complete());
        let w = &out.world;
        assert_eq!(w.gold, Some(1500));
        assert_eq!(w.roster_size, Some(2));
        assert_eq!(w.torch, Some(75));
        assert_eq!(w.clock.week, Some(4));
        assert_eq!(
            w.quests_on_offer.as_deref(),
            Some(&["q1".to_string(), "q2".to_string()][..])
        );
        assert_eq!(out.town.heirlooms.as_ref().unwrap()["bust"], 3);
        assert!(out.town.tree.is_some());
        assert_eq!(out.prep.heroes.len(), 2);
        assert_eq!(out.prep.heroes[0].in_treatment, Some(false));
        assert_eq!(out.prep.heroes[0].stress, Some(20));
        assert_eq!(out.prep.quests[0].length, Some(QuestLength::Short));
    }

    /// Blanks exactly one input; returns the subject the report must name.
    /// Exhaustive: adding an `UnreadField` fails to compile here.
    fn blank(f: UnreadField, r: &mut LiveRead, d: &mut PlanData) -> Option<&'static str> {
        use UnreadField as U;
        match f {
            U::Mode => r.mode = None,
            U::Week => r.week = None,
            U::HeroDeaths => r.hero_deaths = None,
            U::Gold => r
                .wallet
                .as_mut()
                .unwrap()
                .retain(|e| e.kind.as_deref() != Some("gold")),
            U::NonGoldCurrencies => r
                .wallet
                .as_mut()
                .unwrap()
                .retain(|e| e.kind.as_deref() == Some("gold")),
            U::RosterCap => d.roster_cap = None,
            U::Roster => r.roster = None,
            U::HeroClass => r.roster.as_mut().unwrap()[0].class = None,
            U::HeroLevel => r.roster.as_mut().unwrap()[0].level = None,
            U::HeroStatus => r.roster.as_mut().unwrap()[0].status = None,
            U::HeroStress => r.roster.as_mut().unwrap()[0].stress = None,
            U::HeroEquipped => r.roster.as_mut().unwrap()[0].equipped = None,
            U::HeroSkills => r.roster.as_mut().unwrap()[0].skill_launch_masks = None,
            U::HeroBracket => r.roster.as_mut().unwrap()[0].bracket = None,
            U::HeroWorth => r.roster.as_mut().unwrap()[0].worth = None,
            U::HeroDiseases => r.roster.as_mut().unwrap()[0].diseases = None,
            U::HeroQuirks => r.roster.as_mut().unwrap()[0].quirks = None,
            U::HeroQuirkLock => {
                r.roster.as_mut().unwrap()[0].quirks.as_mut().unwrap()[0].locked = None
            }
            U::TrinketStash => r.trinket_stash = None,
            U::Quests => r.quests = None,
            U::QuestLength => r.quests.as_mut().unwrap()[0].length = None,
            U::QuestBracket => r.quests.as_mut().unwrap()[0].bracket = None,
            U::QuestTrinketRequirement => {
                r.quests.as_mut().unwrap()[0].required_trinket_classes = None
            }
            U::QuestValue => r.quests.as_mut().unwrap()[0].value = None,
            U::Selection => r.selection = None,
            U::PurchasedUpgrades => r.purchased_upgrades = None,
            U::UpgradeOffers => d.upgrade_offers = None,
            U::RecruitOffers => r.recruit_offers = None,
            U::Buildings => r.buildings = None,
            U::QuirkBook => d.quirk_book = None,
            U::QuirkRules => d.quirk_rules = None,
            U::TrinketBook => d.trinket_book = None,
            U::Shop => d.shop = None,
            U::ProvisionPolicy => d.policy = None,
            U::LengthProfiles => d.profiles = None,
            U::DataLoaded => d.data_loaded = None,
            U::RaidActive => r.raid_active = None,
            U::Torch => r.torch = None,
            U::Food => r.food = None,
            U::CampPoints => r.camp_points = None,
            U::MapRooms => r.map_rooms_known = None,
        }
        match f {
            U::HeroClass
            | U::HeroLevel
            | U::HeroStatus
            | U::HeroStress
            | U::HeroEquipped
            | U::HeroSkills
            | U::HeroBracket
            | U::HeroWorth
            | U::HeroDiseases
            | U::HeroQuirks
            | U::HeroQuirkLock => Some("1"),
            U::QuestLength | U::QuestBracket | U::QuestTrinketRequirement | U::QuestValue => {
                Some("q1")
            }
            _ => None,
        }
    }

    #[test]
    fn every_unread_field_gets_a_named_na_reason() {
        assert_eq!(UnreadField::ALL.len(), 41);
        for f in UnreadField::ALL {
            let (mut r, mut d) = (full_read(), full_data());
            let subject = blank(*f, &mut r, &mut d);
            let out = build(&r, &d);
            let want = Unread {
                field: *f,
                subject: subject.map(str::to_owned),
                cause: Cause::NotRead,
            };
            assert_eq!(
                out.report.entries(),
                std::slice::from_ref(&want),
                "blanking {:?} must report exactly that field",
                f
            );
            let meta = f.meta();
            assert!(!meta.reason.is_empty() && !meta.name.is_empty());
            assert!(meta.key.starts_with("plan-na-"), "{}", meta.key);
            assert!(!meta.modules.is_empty());
            // Some module's plan is n/a because of it.
            assert!(
                meta.modules
                    .iter()
                    .any(|m| out.report.reasons_for(*m).contains(&&want)),
                "{f:?} not listed for any module"
            );
        }
    }

    /// The modules whose real `rank` answers `MissingInput` or `MissingData`
    /// after `f` is blanked in an otherwise complete read (a raid is under
    /// way and every data domain is loaded, so only `f` can be the cause).
    fn modules_that_refuse(f: UnreadField) -> BTreeSet<ModuleId> {
        use crate::{PlanModule, Unresolved};
        let (mut r, mut d) = (full_read(), full_data());
        r.raid_active = Some(true);
        d.data_loaded = Some(BTreeSet::from([
            OocDomain::Curios,
            OocDomain::Traps,
            OocDomain::Dungeons,
            OocDomain::Campaign,
            OocDomain::Loot,
            OocDomain::Upgrades,
            OocDomain::Inventory,
        ]));
        blank(f, &mut r, &mut d);
        let out = build(&r, &d);
        let town = crate::town::Town::new(out.town, Default::default());
        let prep = crate::prep::Prep::new(out.prep, Default::default());
        // Camp reads its own screen input besides the world; an empty input
        // reaches the world checks first and then stops at `meal_done`, which
        // is not a world field (filtered below), so only `f` can be the cause.
        let camp = crate::camp::Camp::new(Default::default(), Default::default());
        // Likewise `dungeon` reads its own input after the world gate; an
        // empty module stops at `dungeon_input`, which is not a world field
        // (filtered below).
        let dungeon = crate::dungeon::Dungeon::default();
        let mods: [&dyn PlanModule; 5] = [
            &town,
            &prep,
            &dungeon,
            &camp,
            &crate::campaign::CampaignModule,
        ];
        mods.iter()
            .filter(|m| match m.rank(&out.world, &[]) {
                Err(Unresolved::MissingInput(n)) => n != "meal_done" && n != "dungeon_input",
                Err(Unresolved::MissingData(_)) => true,
                _ => false,
            })
            .map(|m| m.id())
            .collect()
    }

    /// An independent table of the consumers of ALL fields (not copied from
    /// `meta`), so a wrong `meta` row is caught.
    #[rustfmt::skip]
    fn expected_consumers(f: UnreadField) -> &'static [ModuleId] {
        use ModuleId::{Campaign as K, Camp as C, Dungeon as D, Prep as P, Town as T};
        use UnreadField as U;
        match f {
            U::Mode => &[P, K],
            U::Week | U::HeroDeaths => &[K],
            U::Gold | U::Roster | U::HeroStatus | U::HeroStress => &[T, P],
            U::NonGoldCurrencies | U::RosterCap | U::HeroBracket | U::HeroWorth
            | U::HeroDiseases | U::HeroQuirks | U::HeroQuirkLock | U::PurchasedUpgrades
            | U::UpgradeOffers | U::RecruitOffers | U::Buildings | U::QuirkBook
            | U::QuirkRules => &[T],
            U::HeroClass | U::HeroLevel | U::HeroEquipped | U::HeroSkills
            | U::TrinketStash | U::Quests | U::QuestLength | U::QuestBracket
            | U::QuestTrinketRequirement | U::QuestValue | U::Selection | U::TrinketBook
            | U::Shop | U::ProvisionPolicy | U::LengthProfiles => &[P],
            U::DataLoaded => &[T, P, D, C, K],
            U::RaidActive => &[D, C],
            U::Torch | U::MapRooms => &[D],
            U::Food | U::CampPoints => &[C],
        }
    }

    /// Every one of the 41 `meta` rows equals the independent table, and
    /// whatever a real module refuses on is listed in the row (a consumer
    /// missing from `meta` fails here; the survivors of the first review,
    /// `DataLoaded` without dungeon, `Mode` without campaign, `HeroLevel`
    /// for town, are all caught).
    #[test]
    fn consumers_of_all_fields_match_the_real_modules() {
        assert_eq!(UnreadField::ALL.len(), 41);
        for f in UnreadField::ALL {
            let want = expected_consumers(*f);
            assert_eq!(f.meta().modules, want, "meta row of {f:?}");
            let refused = modules_that_refuse(*f);
            for m in &refused {
                assert!(
                    f.meta().modules.contains(m),
                    "{f:?}: {} refuses without it but meta does not list it",
                    m.as_str()
                );
            }
        }
    }

    /// Where a module's stub gate or its top-level input check refuses on the
    /// field, the row must name the module: the derived set must equal the
    /// row for these gate fields.
    #[test]
    fn gate_fields_are_exactly_the_modules_that_refuse() {
        use UnreadField as U;
        for f in [
            U::Mode,
            U::Week,
            U::HeroDeaths,
            U::Gold,
            U::Roster,
            U::DataLoaded,
            U::RaidActive,
            U::Torch,
            U::MapRooms,
            U::Food,
            U::CampPoints,
        ] {
            let derived: Vec<ModuleId> = modules_that_refuse(f).into_iter().collect();
            let mut want = f.meta().modules.to_vec();
            want.sort();
            assert_eq!(derived, want, "{f:?}");
        }
    }

    #[test]
    fn field_names_keys_and_reasons_are_unique() {
        let mut names = BTreeSet::new();
        let mut keys = BTreeSet::new();
        let mut reasons = BTreeSet::new();
        for f in UnreadField::ALL {
            let m = f.meta();
            assert!(names.insert(m.name), "dup name {}", m.name);
            assert!(keys.insert(m.key), "dup key {}", m.key);
            assert!(reasons.insert(m.reason), "dup reason {}", m.reason);
            assert_eq!(m.key, format!("plan-na-{}", m.name.replace('_', "-")));
        }
        // ALL has no duplicates.
        let set: BTreeSet<_> = UnreadField::ALL.iter().collect();
        assert_eq!(set.len(), UnreadField::ALL.len());
    }

    #[test]
    fn all_unread_reports_every_top_level_field_and_converts_to_none() {
        let out = build(&LiveRead::default(), &PlanData::default());
        let w = &out.world;
        assert_eq!(
            (
                w.mode,
                w.gold,
                w.roster_size,
                w.torch,
                w.food,
                w.camp_points
            ),
            (None, None, None, None, None, None)
        );
        assert_eq!(w.clock, Clock::default());
        assert!(w.quests_on_offer.is_none() && w.raid_active.is_none());
        assert!(w.map_rooms_known.is_none() && w.data_loaded.is_none());
        assert!(out.town.heroes.is_empty() && out.town.tree.is_none());
        assert!(out.town.heirlooms.is_none() && out.town.buildings.is_none());
        assert!(out.prep.heroes.is_empty() && out.prep.quests.is_empty());
        assert!(out.prep.selection.is_none() && out.prep.shop.is_none());
        // Per-item fields have no items to report on; everything else does.
        let per_item = [
            UnreadField::HeroClass,
            UnreadField::HeroLevel,
            UnreadField::HeroStatus,
            UnreadField::HeroStress,
            UnreadField::HeroEquipped,
            UnreadField::HeroSkills,
            UnreadField::HeroBracket,
            UnreadField::HeroWorth,
            UnreadField::HeroDiseases,
            UnreadField::HeroQuirks,
            UnreadField::HeroQuirkLock,
            UnreadField::QuestLength,
            UnreadField::QuestBracket,
            UnreadField::QuestTrinketRequirement,
            UnreadField::QuestValue,
        ];
        for f in UnreadField::ALL {
            assert_eq!(
                out.report.has(*f),
                !per_item.contains(f),
                "{f:?}: all-unread report"
            );
        }
        assert!(
            out.report
                .entries()
                .iter()
                .all(|u| u.cause == Cause::NotRead && u.subject.is_none())
        );
    }

    #[test]
    fn unread_inputs_make_the_real_modules_answer_na() {
        use crate::{PlanModule, Unresolved};
        let out = build(&LiveRead::default(), &PlanData::default());
        let town = crate::town::Town::new(out.town, Default::default());
        let prep = crate::prep::Prep::new(out.prep, Default::default());
        assert!(matches!(
            town.rank(&out.world, &[]),
            Err(Unresolved::MissingInput(_))
        ));
        assert!(matches!(
            prep.rank(&out.world, &[]),
            Err(Unresolved::MissingInput(_))
        ));
        assert!(!out.report.reasons_for(ModuleId::Town).is_empty());
        assert!(!out.report.reasons_for(ModuleId::Prep).is_empty());
    }

    #[test]
    fn unusable_values_become_none_never_clamped() {
        let mut r = full_read();
        r.torch = Some(101.0);
        r.food = Some(-1);
        r.week = Some(-3);
        r.camp_points = Some(i32::MIN);
        r.roster.as_mut().unwrap()[0].stress = Some(f32::NAN);
        r.roster.as_mut().unwrap()[1].stress = Some(-0.5);
        r.quests.as_mut().unwrap()[0].value = Some(f64::INFINITY);
        let out = build(&r, &full_data());
        assert_eq!(out.world.torch, None);
        assert_eq!(out.world.food, None);
        assert_eq!(out.world.clock.week, None);
        assert_eq!(out.world.camp_points, None);
        assert_eq!(out.prep.heroes[0].stress, None);
        assert_eq!(out.prep.heroes[1].stress, None);
        assert_eq!(out.prep.quests[0].value, None);
        assert!(
            out.report
                .entries()
                .iter()
                .all(|u| u.cause == Cause::Unusable)
        );
        for f in [
            UnreadField::Torch,
            UnreadField::Food,
            UnreadField::Week,
            UnreadField::CampPoints,
            UnreadField::HeroStress,
            UnreadField::QuestValue,
        ] {
            assert!(out.report.has(f), "{f:?}");
        }
        // Boundary values are usable.
        let mut r = full_read();
        r.torch = Some(0.0);
        r.food = Some(0);
        r.roster.as_mut().unwrap()[0].stress = Some(0.0);
        let out = build(&r, &full_data());
        assert!(out.report.is_complete());
        assert_eq!((out.world.torch, out.world.food), (Some(0), Some(0)));
    }

    /// The stress upper guard is a reader garbage guard [unverified]: just
    /// above it is unusable, at it is usable, a huge value never gets in.
    #[test]
    fn stress_upper_guard_and_fractions() {
        let stress_of = |v: f32| {
            let mut r = full_read();
            r.roster.as_mut().unwrap()[0].stress = Some(v);
            let out = build(&r, &full_data());
            (
                out.prep.heroes[0].stress,
                out.town.heroes[0].stress,
                out.report,
            )
        };
        let (p, t, rep) = stress_of(1000.0);
        assert_eq!((p, t), (Some(1000), Some(1000)));
        assert!(rep.is_complete());
        for bad in [1000.5_f32, f32::MAX, f32::INFINITY, 75.5, 99.5, 0.5] {
            let (p, t, rep) = stress_of(bad);
            assert_eq!((p, t), (None, None), "{bad}");
            assert!(
                rep.entries().iter().all(|u| u.cause == Cause::Unusable)
                    && rep.has(UnreadField::HeroStress),
                "{bad}"
            );
        }
        assert_eq!(stress_of(100.0).0, Some(100));
    }

    /// A fraction is unusable, never rounded across a threshold.
    #[test]
    fn non_integer_torch_is_unusable_not_rounded() {
        for bad in [75.5_f32, 99.5, 0.5, 100.5] {
            let mut r = full_read();
            r.torch = Some(bad);
            let out = build(&r, &full_data());
            assert_eq!(out.world.torch, None, "{bad}");
            assert_eq!(
                out.report.entries(),
                &[Unread {
                    field: UnreadField::Torch,
                    subject: None,
                    cause: Cause::Unusable
                }]
            );
        }
        for good in [0.0_f32, 76.0, 100.0] {
            let mut r = full_read();
            r.torch = Some(good);
            assert_eq!(build(&r, &full_data()).world.torch, Some(good as u8));
        }
    }

    #[test]
    fn wallet_rules() {
        let w = |entries: Vec<(Option<&str>, Option<i32>)>| {
            let mut r = full_read();
            r.wallet = Some(
                entries
                    .into_iter()
                    .map(|(k, a)| WalletRead {
                        kind: k.map(str::to_owned),
                        amount: a,
                    })
                    .collect(),
            );
            build(&r, &full_data())
        };
        // Zero gold is a read value, not "unread".
        let o = w(vec![(Some("gold"), Some(0)), (Some("bust"), Some(0))]);
        assert_eq!(o.world.gold, Some(0));
        assert!(o.report.is_complete());
        // Negative gold, duplicate gold entries.
        let o = w(vec![(Some("gold"), Some(-1)), (Some("bust"), Some(1))]);
        assert_eq!(o.world.gold, None);
        assert_eq!(o.report.entries().len(), 1);
        assert_eq!(o.report.entries()[0].cause, Cause::Unusable);
        let o = w(vec![
            (Some("gold"), Some(5)),
            (Some("gold"), Some(6)),
            (Some("bust"), Some(1)),
        ]);
        assert_eq!(o.world.gold, None);
        assert_eq!(o.report.entries()[0].cause, Cause::Unusable);
        // Gold amount missing: not read.
        let o = w(vec![(Some("gold"), None), (Some("bust"), Some(1))]);
        assert_eq!(o.world.gold, None);
        assert_eq!(o.report.entries()[0].cause, Cause::NotRead);
        // An entry with no kind spoils both totals.
        let o = w(vec![
            (None, Some(4)),
            (Some("gold"), Some(5)),
            (Some("bust"), Some(1)),
        ]);
        assert_eq!((o.world.gold, o.town.heirlooms.clone()), (None, None));
        assert!(o.report.has(UnreadField::Gold) && o.report.has(UnreadField::NonGoldCurrencies));
        // A bad heirloom amount spoils the heirlooms only.
        let o = w(vec![(Some("gold"), Some(5)), (Some("bust"), Some(-2))]);
        assert_eq!(o.world.gold, Some(5));
        assert_eq!(o.town.heirlooms, None);
        // A repeated heirloom kind is ambiguous.
        let o = w(vec![
            (Some("gold"), Some(5)),
            (Some("bust"), Some(2)),
            (Some("bust"), Some(2)),
        ]);
        assert_eq!(o.town.heirlooms, None);
        // Gold only: heirlooms not proven, so unread.
        let o = w(vec![(Some("gold"), Some(5))]);
        assert_eq!(o.world.gold, Some(5));
        assert_eq!(o.town.heirlooms, None);
        assert!(o.report.has(UnreadField::NonGoldCurrencies));
    }

    #[test]
    fn duplicate_or_empty_ids_make_the_roster_and_quests_unusable() {
        let mut r = full_read();
        r.roster = Some(vec![hero("1"), hero("1")]);
        let out = build(&r, &full_data());
        assert_eq!(out.world.roster_size, None);
        assert!(out.prep.heroes.is_empty() && out.town.heroes.is_empty());
        assert_eq!(
            out.report.entries(),
            &[Unread {
                field: UnreadField::Roster,
                subject: None,
                cause: Cause::Unusable
            }]
        );
        let mut r = full_read();
        r.roster = Some(vec![hero("")]);
        assert_eq!(build(&r, &full_data()).world.roster_size, None);
        let mut r = full_read();
        r.quests = Some(vec![quest("q"), quest("q")]);
        let out = build(&r, &full_data());
        assert_eq!(out.world.quests_on_offer, None);
        assert!(out.prep.quests.is_empty());
        assert!(out.report.has(UnreadField::Quests));
    }

    #[test]
    fn hero_status_for_prep_fails_closed() {
        for (st, want, reported) in [
            (HeroStatus::Idle, Some(false), false),
            (HeroStatus::InTreatment, Some(true), false),
            (HeroStatus::Away, None, true),
            (HeroStatus::OnExpedition, None, true),
        ] {
            let mut r = full_read();
            r.roster.as_mut().unwrap()[0].status = Some(st);
            let out = build(&r, &full_data());
            assert_eq!(out.prep.heroes[0].in_treatment, want, "{st:?}");
            assert_eq!(out.report.has(UnreadField::HeroStatus), reported, "{st:?}");
            // The town input keeps the real status.
            assert_eq!(out.town.heroes[0].status, Some(st));
        }
    }

    #[test]
    fn empty_trinket_requirement_needs_a_recorded_decision() {
        let mut r = full_read();
        r.quests.as_mut().unwrap()[0].required_trinket_classes = Some(vec![]);
        let out = build(&r, &full_data());
        assert_eq!(out.prep.quests[0].required_trinket_classes, None);
        assert_eq!(
            out.report.entries(),
            &[Unread {
                field: UnreadField::QuestTrinketRequirement,
                subject: Some("q1".into()),
                cause: Cause::Unusable
            }]
        );
        // Only a decision id (`D-` and a number) sources it: not "", not
        // arbitrary text, not a bare prefix.
        for bad in ["", "x", "no decision", "D-", "D-x", "d-072", " D-072"] {
            let mut d = full_data();
            d.empty_trinket_requirement_source = Some(bad);
            let out = build(&r, &d);
            assert_eq!(out.prep.quests[0].required_trinket_classes, None, "{bad:?}");
            assert!(
                out.report.has(UnreadField::QuestTrinketRequirement),
                "{bad:?}"
            );
        }
        for good in ["D-000 (test)", "D-072"] {
            let mut d = full_data();
            d.empty_trinket_requirement_source = Some(good);
            let out = build(&r, &d);
            assert_eq!(out.prep.quests[0].required_trinket_classes, Some(vec![]));
            assert!(out.report.is_complete());
        }
    }

    #[test]
    fn upgrade_tree_needs_both_halves() {
        let mut r = full_read();
        r.purchased_upgrades = None;
        let out = build(&r, &full_data());
        assert!(out.town.tree.is_none());
        assert_eq!(out.report.entries().len(), 1);
        let mut d = full_data();
        d.upgrade_offers = None;
        let out = build(&full_read(), &d);
        assert!(out.town.tree.is_none());
        assert!(out.report.has(UnreadField::UpgradeOffers));
        // Both: two entries.
        let out = build(&r, &d);
        assert!(out.report.has(UnreadField::UpgradeOffers));
        assert!(out.report.has(UnreadField::PurchasedUpgrades));
    }

    #[test]
    fn non_option_tables_are_empty_and_reported() {
        let mut d = full_data();
        d.quirk_book = None;
        d.trinket_book = None;
        let out = build(&full_read(), &d);
        assert!(out.town.quirk_book.is_empty() && out.prep.book.is_empty());
        assert!(out.report.has(UnreadField::QuirkBook));
        assert!(out.report.has(UnreadField::TrinketBook));
    }

    #[test]
    fn report_has_no_duplicates_and_is_deterministic() {
        let (r, d) = (LiveRead::default(), PlanData::default());
        let a = build(&r, &d);
        let b = build(&r, &d);
        assert_eq!(a, b);
        let mut seen = Vec::new();
        for u in a.report.entries() {
            assert!(!seen.contains(&u), "dup {u:?}");
            seen.push(u);
        }
    }

    #[test]
    fn shared_hero_fields_are_reported_once() {
        let mut r = full_read();
        r.roster.as_mut().unwrap()[0].stress = None;
        let out = build(&r, &full_data());
        assert_eq!(out.report.entries().len(), 1);
        let reasons_t = out.report.reasons_for(ModuleId::Town);
        let reasons_p = out.report.reasons_for(ModuleId::Prep);
        assert_eq!(reasons_t.len(), 1);
        assert_eq!(reasons_p.len(), 1);
        assert!(out.report.reasons_for(ModuleId::Camp).is_empty());
    }
}
