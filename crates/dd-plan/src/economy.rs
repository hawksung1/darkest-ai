//! Gold and heirloom arithmetic for the `town` module (planner.md 5.1, A4):
//! costs, the wallet, a spend ledger that can never overspend, the
//! second-hand wiki price tables, and the **upgrade ordering** with
//! prerequisites and heirloom costs. Pure functions, no I/O.
//!
//! Rule 3 applies to prices: a price that was not read is `None`
//! (`Option<Cost>`), never zero. Everything here that compares a cost with a
//! wallet uses checked integer arithmetic; a sum that would overflow is
//! refused, not wrapped.
//!
//! Sources: the treatment price tables are the wiki figures of
//! `docs/research/rules-batch1-curios-town-camp.md` section 2 [wiki,
//! second-hand, unverified against the game]. The cost column of a bracket is
//! the fetch model's *inference* from tab labels (Apprentice, Veteran,
//! Champion) and how a hero's resolve level maps to a bracket is not in any
//! source, so a hero's [`CostBracket`] is caller data. Building upgrade
//! costs, including which heirloom kinds they take, are **not** sourced in
//! the repo (the Hamlet page has no per-level costs): they are caller data
//! only.

use std::collections::{BTreeMap, BTreeSet};

use crate::{Resolved, Unresolved};

/// A price: gold plus counts of heirloom kinds (internal kind ids, for
/// example the four DD1 heirlooms; the planner never names one).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Cost {
    /// Gold.
    pub gold: u64,
    /// Heirloom count per kind id.
    pub heirlooms: BTreeMap<String, u64>,
}

impl Cost {
    /// A gold-only price.
    pub fn gold(gold: u64) -> Self {
        Self {
            gold,
            heirlooms: BTreeMap::new(),
        }
    }

    /// Adds heirlooms of one kind (builder style).
    pub fn with_heirloom(mut self, kind: &str, n: u64) -> Self {
        *self.heirlooms.entry(kind.to_string()).or_insert(0) += n;
        self
    }

    /// Total heirloom pieces over all kinds (saturating).
    pub fn heirloom_total(&self) -> u64 {
        self.heirlooms
            .values()
            .fold(0u64, |a, n| a.saturating_add(*n))
    }

    /// One scalar for **ranking only** (never for affordability): gold plus
    /// each heirloom piece counted as `gold_per_heirloom` gold. `f64`
    /// rounding is fine here because no purchase depends on it.
    pub fn weighted(&self, gold_per_heirloom: f64) -> f64 {
        self.gold as f64 + self.heirloom_total() as f64 * gold_per_heirloom
    }

    /// Sum of two costs; `None` when any component would overflow.
    pub fn checked_add(&self, other: &Cost) -> Option<Cost> {
        let gold = self.gold.checked_add(other.gold)?;
        let mut heirlooms = self.heirlooms.clone();
        for (k, n) in &other.heirlooms {
            let slot = heirlooms.entry(k.clone()).or_insert(0);
            *slot = slot.checked_add(*n)?;
        }
        Some(Cost { gold, heirlooms })
    }
}

/// What the estate holds. A kind that is absent counts as none held: the
/// wallet only ever refuses, it never invents stock.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Wallet {
    /// Gold.
    pub gold: u64,
    /// Heirlooms held per kind id.
    pub heirlooms: BTreeMap<String, u64>,
}

impl Wallet {
    /// Whether the wallet covers `cost` in every component.
    pub fn can_afford(&self, cost: &Cost) -> bool {
        cost.gold <= self.gold
            && cost
                .heirlooms
                .iter()
                .all(|(k, n)| *n <= self.heirlooms.get(k).copied().unwrap_or(0))
    }
}

/// A running balance for one plan: starts from the wallet less a gold
/// reserve and refuses any spend that the balance does not cover. The only
/// way to add to `spent` is [`Ledger::try_spend`], which checks first, so a
/// plan built through a ledger cannot exceed the wallet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ledger {
    remaining: Wallet,
    spent: Cost,
}

impl Ledger {
    /// A ledger over `wallet`, keeping `gold_reserve` gold out of reach.
    pub fn new(wallet: &Wallet, gold_reserve: u64) -> Self {
        Self {
            remaining: Wallet {
                gold: wallet.gold.saturating_sub(gold_reserve),
                heirlooms: wallet.heirlooms.clone(),
            },
            spent: Cost::default(),
        }
    }

    /// Whether `cost` fits the balance.
    pub fn can_afford(&self, cost: &Cost) -> bool {
        self.remaining.can_afford(cost)
    }

    /// Spends `cost` if it fits; `false` and no change otherwise.
    pub fn try_spend(&mut self, cost: &Cost) -> bool {
        if !self.can_afford(cost) {
            return false;
        }
        let Some(total) = self.spent.checked_add(cost) else {
            return false;
        };
        self.remaining.gold -= cost.gold;
        for (k, n) in &cost.heirlooms {
            // `can_afford` proved the kind is held with at least `n`.
            if let Some(held) = self.remaining.heirlooms.get_mut(k) {
                *held -= n;
            }
        }
        self.spent = total;
        true
    }

    /// What is left (reserve not included).
    pub fn remaining(&self) -> &Wallet {
        &self.remaining
    }

    /// Everything spent so far.
    pub fn spent(&self) -> &Cost {
        &self.spent
    }
}

/// Price bracket of a hero (cost column of the town buildings). The mapping
/// from resolve level is not sourced: the caller supplies it per hero.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CostBracket {
    /// First column [wiki, inferred order].
    Apprentice,
    /// Second column.
    Veteran,
    /// Third column.
    Champion,
}

impl CostBracket {
    /// All brackets.
    pub const ALL: [CostBracket; 3] = [
        CostBracket::Apprentice,
        CostBracket::Veteran,
        CostBracket::Champion,
    ];

    fn idx(self) -> usize {
        match self {
            CostBracket::Apprentice => 0,
            CostBracket::Veteran => 1,
            CostBracket::Champion => 2,
        }
    }
}

/// Second-hand wiki tables, tag [wiki]: `docs/research/rules-batch1-curios-
/// town-camp.md` section 2. **Unverified against the game** (experiment
/// E-TOWN would settle them). Nothing in this module is a default: a caller
/// chooses to use these tables, or supplies its own.
pub mod wiki {
    use super::{Cost, CostBracket};
    use std::collections::BTreeMap;

    /// Base gold price per bracket of the three stress-relief tiers shared by
    /// the Abbey (Cloister, Transept, Penance Hall) and the Tavern (Bar,
    /// Gambling Hall, Brothel): tier 0, 1, 2.
    const STRESS_BASE: [[u64; 3]; 3] = [[1000, 1400, 1800], [1250, 1750, 2250], [1500, 2100, 2700]];
    /// Abbey prices by tier, then cost-upgrade level (0 = none, 1 = -15%
    /// row, 2 = -30% row), then bracket, copied from the doc's table. The
    /// rows are **not** a uniform percent off the base (Transept 1250 gives
    /// 1050 and 900), so they are stored as listed, not computed.
    const ABBEY: [[[u64; 3]; 3]; 3] = [
        [[1000, 1400, 1800], [850, 1190, 1530], [700, 980, 1260]],
        [[1250, 1750, 2250], [1050, 1470, 1890], [900, 1260, 1620]],
        [[1500, 2100, 2700], [1300, 1820, 2340], [1100, 1540, 1980]],
    ];
    /// Stress relief per tier at relief upgrade level 0, 1, 2 (base / after
    /// the first / after the second relief upgrade).
    const STRESS_RELIEF: [[u16; 3]; 3] = [[45, 56, 70], [55, 69, 86], [65, 81, 100]];
    /// Sanitarium base prices per bracket: remove a negative quirk, remove a
    /// locked negative quirk, lock or remove a positive quirk, treat a
    /// disease.
    const SANI_NEGATIVE: [u64; 3] = [1500, 2100, 2700];
    const SANI_LOCKED_NEGATIVE: [u64; 3] = [5000, 7000, 9000];
    const SANI_POSITIVE: [u64; 3] = [7500, 10500, 13500];
    const SANI_DISEASE: [u64; 3] = [750, 1050, 1350];

    /// `price` less `discount_percent` percent, rounded down. Used for the
    /// Sanitarium only ("Treatment Library levels cut quirk costs by 10%
    /// each", Medical Devices 13%): the wiki text does not say whether
    /// several discount upgrades add or compound, so the caller states the
    /// **combined** percent it has read.
    pub fn discounted(price: u64, discount_percent: u8) -> u64 {
        let keep = 100u64.saturating_sub(u64::from(discount_percent));
        // price * keep cannot overflow for any real price; saturate anyway.
        price.saturating_mul(keep) / 100
    }

    /// Price of a stress-relief tier (0..=2) at base cost (no discount
    /// upgrade), Abbey and Tavern alike.
    pub fn stress_base_price(tier: usize, bracket: CostBracket) -> Option<Cost> {
        Some(Cost::gold(STRESS_BASE.get(tier)?[bracket.idx()]))
    }

    /// Abbey price of a tier (0..=2) at cost-upgrade level (0..=2).
    pub fn abbey_price(tier: usize, level: usize, bracket: CostBracket) -> Option<Cost> {
        Some(Cost::gold(ABBEY.get(tier)?.get(level)?[bracket.idx()]))
    }

    /// Relief of a stress tier (0..=2) at relief upgrade level (0..=2).
    pub fn stress_relief(tier: usize, level: usize) -> Option<u16> {
        STRESS_RELIEF.get(tier)?.get(level).copied()
    }

    /// Abbey price table over all brackets of a tier at a cost level.
    pub fn abbey_prices(tier: usize, level: usize) -> Option<BTreeMap<CostBracket, Cost>> {
        CostBracket::ALL
            .iter()
            .map(|b| Some((*b, abbey_price(tier, level, *b)?)))
            .collect()
    }

    /// Which Sanitarium price list.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum SanitariumService {
        /// Remove a negative quirk.
        RemoveNegative,
        /// Remove a locked negative quirk.
        RemoveLockedNegative,
        /// Lock or remove a positive quirk.
        LockPositive,
        /// Treat a disease.
        Disease,
    }

    /// Price table over all brackets of a Sanitarium service.
    pub fn sanitarium_prices(
        service: SanitariumService,
        discount_percent: u8,
    ) -> BTreeMap<CostBracket, Cost> {
        let base = match service {
            SanitariumService::RemoveNegative => SANI_NEGATIVE,
            SanitariumService::RemoveLockedNegative => SANI_LOCKED_NEGATIVE,
            SanitariumService::LockPositive => SANI_POSITIVE,
            SanitariumService::Disease => SANI_DISEASE,
        };
        CostBracket::ALL
            .iter()
            .map(|b| (*b, Cost::gold(discounted(base[b.idx()], discount_percent))))
            .collect()
    }
}

/// One building upgrade on offer. `None` = not read (rule 3).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct UpgradeOffer {
    /// Internal upgrade id.
    pub id: String,
    /// Building the upgrade belongs to.
    pub building: String,
    /// Price. `None` = unknown price (the upgrade is not offered, never
    /// treated as free).
    pub cost: Option<Cost>,
    /// Caller-normalised worth of owning the upgrade (same unit as the other
    /// town utility terms). `None` = not read.
    pub value: Option<f64>,
    /// Ids of upgrades that must be owned first. `Some(vec![])` = none
    /// needed; `None` = not read.
    pub requires: Option<Vec<String>>,
}

/// The upgrade tree of the town: offers plus the set already owned.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct UpgradeTree {
    /// Every upgrade the caller knows, owned or not.
    pub offers: Vec<UpgradeOffer>,
    /// Ids already purchased.
    pub purchased: BTreeSet<String>,
}

impl UpgradeTree {
    fn index(&self, id: &str) -> Option<usize> {
        self.offers.iter().position(|o| o.id == id)
    }

    /// The missing upgrades (in buy order, prerequisites first, `target`
    /// last) needed to own `target`. Empty when `target` is owned already.
    /// Unresolved when any step has an unread price, worth or prerequisite
    /// list, names a prerequisite that is neither owned nor in the tree, or
    /// the prerequisites form a cycle.
    pub fn chain(&self, target: usize) -> Resolved<Vec<usize>> {
        let mut order = Vec::new();
        let mut visiting = Vec::new();
        self.visit(target, &mut visiting, &mut order)?;
        Ok(order)
    }

    fn visit(&self, i: usize, visiting: &mut Vec<usize>, order: &mut Vec<usize>) -> Resolved<()> {
        let o = &self.offers[i];
        if self.purchased.contains(&o.id) || order.contains(&i) {
            return Ok(());
        }
        if visiting.contains(&i) {
            return Err(Unresolved::Unsupported("upgrade prerequisite cycle"));
        }
        if o.cost.is_none() {
            return Err(Unresolved::MissingInput("upgrade.cost"));
        }
        if o.value.is_none() {
            return Err(Unresolved::MissingInput("upgrade.value"));
        }
        let requires = o
            .requires
            .as_ref()
            .ok_or(Unresolved::MissingInput("upgrade.requires"))?;
        visiting.push(i);
        for r in requires {
            if self.purchased.contains(r) {
                continue;
            }
            let j = self
                .index(r)
                .ok_or(Unresolved::MissingInput("upgrade.prerequisite"))?;
            self.visit(j, visiting, order)?;
        }
        visiting.pop();
        order.push(i);
        Ok(())
    }

    /// Total value and total weighted cost of a chain.
    fn chain_totals(&self, chain: &[usize], gold_per_heirloom: f64) -> (f64, f64) {
        let mut value = 0.0;
        let mut cost = 0.0;
        for &i in chain {
            // `chain` only holds offers whose value and cost were read.
            value += self.offers[i].value.unwrap_or(0.0);
            cost += self.offers[i]
                .cost
                .as_ref()
                .map_or(0.0, |c| c.weighted(gold_per_heirloom));
        }
        (value, cost)
    }

    /// Whether every prerequisite of `i` is owned (so it can be bought now).
    /// `None` when the prerequisite list was not read.
    pub fn buyable_now(&self, i: usize) -> Option<bool> {
        let o = &self.offers[i];
        if self.purchased.contains(&o.id) {
            return Some(false);
        }
        let req = o.requires.as_ref()?;
        Some(req.iter().all(|r| self.purchased.contains(r)))
    }

    /// Best value per weighted cost over every chain that contains `i`
    /// (prerequisites share the credit of what they unlock). `None` when no
    /// chain through `i` is resolved or its cost is zero (a free upgrade has
    /// no ratio; the caller then uses the upgrade's own value).
    pub fn best_ratio_through(&self, i: usize, gold_per_heirloom: f64) -> Option<f64> {
        let mut best: Option<f64> = None;
        for target in 0..self.offers.len() {
            let Ok(chain) = self.chain(target) else {
                continue;
            };
            if !chain.contains(&i) {
                continue;
            }
            let (v, c) = self.chain_totals(&chain, gold_per_heirloom);
            if c > 0.0 && v.is_finite() {
                let r = v / c;
                if best.is_none_or(|b| r > b) {
                    best = Some(r);
                }
            }
        }
        best
    }
}

/// The result of [`order_upgrades`].
#[derive(Debug, Clone, PartialEq)]
pub struct UpgradeOrder {
    /// Upgrade ids in the order to buy them, prerequisites before the
    /// upgrades they unlock. Only upgrades with a resolved chain.
    pub order: Vec<String>,
    /// Upgrades left out with the reason (unread price, worth, prerequisite
    /// list, a cycle).
    pub skipped: Vec<(String, Unresolved)>,
}

/// Orders the not-yet-owned upgrades by value per weighted cost of the whole
/// chain needed to own them (heirlooms counted as `gold_per_heirloom` gold,
/// for ranking only). The best chain is taken first, prerequisites before the
/// upgrade, then the rest are re-ranked with that chain owned. Ties keep the
/// order of `offers`. Deterministic.
pub fn order_upgrades(tree: &UpgradeTree, gold_per_heirloom: f64) -> UpgradeOrder {
    let mut tree = tree.clone();
    let mut skipped: Vec<(String, Unresolved)> = Vec::new();
    for (pos, o) in tree.offers.iter().enumerate() {
        if tree.purchased.contains(&o.id) {
            continue;
        }
        // By position: an id lookup would hit the first of two equal ids.
        if let Err(e) = tree.chain(pos) {
            skipped.push((o.id.clone(), e));
        }
    }
    let mut order: Vec<String> = Vec::new();
    loop {
        let mut best: Option<(usize, Vec<usize>, f64, f64)> = None;
        for t in 0..tree.offers.len() {
            if tree.purchased.contains(&tree.offers[t].id) {
                continue;
            }
            let Ok(chain) = tree.chain(t) else { continue };
            let (v, c) = tree.chain_totals(&chain, gold_per_heirloom);
            if !v.is_finite() || !c.is_finite() {
                continue;
            }
            // Compare v/c by cross multiplication; a zero cost sorts first.
            let better = match &best {
                None => true,
                Some((_, _, bv, bc)) => (v * bc).total_cmp(&(bv * c)).is_gt(),
            };
            if better {
                best = Some((t, chain, v, c));
            }
        }
        let Some((_, chain, _, _)) = best else { break };
        for i in chain {
            let id = tree.offers[i].id.clone();
            tree.purchased.insert(id.clone());
            order.push(id);
        }
    }
    UpgradeOrder { order, skipped }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(gold: u64) -> Cost {
        Cost::gold(gold)
    }

    fn offer(id: &str, cost: u64, value: f64, req: &[&str]) -> UpgradeOffer {
        UpgradeOffer {
            id: id.into(),
            building: "abbey".into(),
            cost: Some(c(cost)),
            value: Some(value),
            requires: Some(req.iter().map(|s| s.to_string()).collect()),
        }
    }

    #[test]
    fn wallet_never_overspends_any_component() {
        let w = Wallet {
            gold: 100,
            heirlooms: [("bust".to_string(), 3)].into(),
        };
        assert!(w.can_afford(&c(100)));
        assert!(!w.can_afford(&c(101)));
        assert!(w.can_afford(&c(0).with_heirloom("bust", 3)));
        assert!(!w.can_afford(&c(0).with_heirloom("bust", 4)));
        // A kind the wallet does not list is none held.
        assert!(!w.can_afford(&c(0).with_heirloom("deed", 1)));
    }

    #[test]
    fn ledger_refuses_and_tracks_exactly() {
        let w = Wallet {
            gold: 1000,
            heirlooms: [("bust".to_string(), 2)].into(),
        };
        let mut l = Ledger::new(&w, 200);
        assert!(l.try_spend(&c(500)));
        assert!(!l.try_spend(&c(301)), "reserve of 200 is out of reach");
        assert_eq!(l.remaining().gold, 300);
        assert!(l.try_spend(&c(300).with_heirloom("bust", 2)));
        assert!(!l.try_spend(&c(0).with_heirloom("bust", 1)));
        assert_eq!(l.spent().gold, 800);
        assert_eq!(l.spent().heirlooms["bust"], 2);
        // A refused spend changed nothing.
        assert_eq!(l.remaining().gold, 0);
    }

    #[test]
    fn reserve_above_gold_leaves_nothing() {
        let w = Wallet {
            gold: 50,
            heirlooms: BTreeMap::new(),
        };
        let mut l = Ledger::new(&w, 500);
        assert!(!l.try_spend(&c(1)));
        assert!(l.try_spend(&c(0)));
    }

    #[test]
    fn checked_add_refuses_overflow() {
        assert!(c(u64::MAX).checked_add(&c(1)).is_none());
        let a = c(0).with_heirloom("x", u64::MAX);
        assert!(a.checked_add(&c(0).with_heirloom("x", 1)).is_none());
    }

    #[test]
    fn wiki_tables_match_the_research_doc() {
        // Abbey Cloister, Veteran: 1400 base, 1190 at the first cost
        // upgrade, 980 at the second.
        let v = CostBracket::Veteran;
        assert_eq!(wiki::abbey_price(0, 0, v), Some(c(1400)));
        assert_eq!(wiki::abbey_price(0, 1, v), Some(c(1190)));
        assert_eq!(wiki::abbey_price(0, 2, v), Some(c(980)));
        // Transept, Champion, lowest row: 1620 (not 30% off 2250).
        assert_eq!(
            wiki::abbey_price(1, 2, CostBracket::Champion),
            Some(c(1620))
        );
        assert_eq!(wiki::stress_base_price(2, v), Some(c(2100)));
        assert_eq!(wiki::stress_relief(2, 2), Some(100));
        assert_eq!(wiki::stress_relief(3, 0), None);
        assert_eq!(wiki::abbey_price(3, 0, v), None);
        assert_eq!(wiki::abbey_price(0, 3, v), None);
        assert_eq!(wiki::abbey_prices(0, 0).unwrap().len(), 3);
        let t = wiki::sanitarium_prices(wiki::SanitariumService::Disease, 0);
        assert_eq!(t[&CostBracket::Apprentice], c(750));
        let t = wiki::sanitarium_prices(wiki::SanitariumService::LockPositive, 10);
        assert_eq!(t[&CostBracket::Champion], c(12150));
    }

    #[test]
    fn upgrade_chain_puts_prerequisites_first() {
        let tree = UpgradeTree {
            offers: vec![
                offer("c", 100, 5.0, &["b"]),
                offer("b", 100, 0.0, &["a"]),
                offer("a", 100, 0.0, &[]),
            ],
            purchased: BTreeSet::new(),
        };
        assert_eq!(tree.chain(0).unwrap(), vec![2, 1, 0]);
        let mut owned = tree.clone();
        owned.purchased.insert("a".into());
        assert_eq!(owned.chain(0).unwrap(), vec![1, 0]);
        assert_eq!(tree.buyable_now(2), Some(true));
        assert_eq!(tree.buyable_now(0), Some(false));
    }

    #[test]
    fn unread_parts_and_cycles_are_unresolved() {
        let mut o = offer("x", 100, 1.0, &[]);
        o.cost = None;
        let tree = UpgradeTree {
            offers: vec![o],
            purchased: BTreeSet::new(),
        };
        assert_eq!(tree.chain(0), Err(Unresolved::MissingInput("upgrade.cost")));
        let mut o = offer("x", 100, 1.0, &[]);
        o.requires = None;
        let tree = UpgradeTree {
            offers: vec![o],
            purchased: BTreeSet::new(),
        };
        assert_eq!(
            tree.chain(0),
            Err(Unresolved::MissingInput("upgrade.requires"))
        );
        assert_eq!(tree.buyable_now(0), None);
        let tree = UpgradeTree {
            offers: vec![offer("x", 1, 1.0, &["ghost"])],
            purchased: BTreeSet::new(),
        };
        assert_eq!(
            tree.chain(0),
            Err(Unresolved::MissingInput("upgrade.prerequisite"))
        );
        let tree = UpgradeTree {
            offers: vec![offer("p", 1, 1.0, &["q"]), offer("q", 1, 1.0, &["p"])],
            purchased: BTreeSet::new(),
        };
        assert!(matches!(tree.chain(0), Err(Unresolved::Unsupported(_))));
        let ord = order_upgrades(&tree, 1000.0);
        assert!(ord.order.is_empty());
        assert_eq!(ord.skipped.len(), 2);
    }

    #[test]
    fn order_prefers_value_per_chain_cost_and_counts_heirlooms() {
        // Cheap-but-small beats big-but-pricey by ratio; a heirloom price is
        // weighed in gold-equivalents.
        let mut heir = offer("heir", 0, 4.0, &[]);
        heir.cost = Some(c(0).with_heirloom("bust", 10));
        let tree = UpgradeTree {
            offers: vec![
                offer("big", 3000, 3.0, &[]),
                offer("small", 500, 1.0, &[]),
                heir,
            ],
            purchased: BTreeSet::new(),
        };
        // 1 heirloom = 100 gold: heir costs 1000 for value 4: ratio 0.004,
        // small 0.002, big 0.001.
        let o = order_upgrades(&tree, 100.0);
        assert_eq!(o.order, vec!["heir", "small", "big"]);
        // At 1000 gold per heirloom the heirloom upgrade costs 10000: last.
        let o = order_upgrades(&tree, 1000.0);
        assert_eq!(o.order, vec!["small", "big", "heir"]);
    }

    #[test]
    fn a_worthless_prerequisite_is_bought_for_what_it_unlocks() {
        let tree = UpgradeTree {
            offers: vec![
                offer("gate", 100, 0.0, &[]),
                offer("prize", 100, 10.0, &["gate"]),
                offer("meh", 100, 0.5, &[]),
            ],
            purchased: BTreeSet::new(),
        };
        let o = order_upgrades(&tree, 100.0);
        assert_eq!(o.order, vec!["gate", "prize", "meh"]);
        // The gate shares the chain's credit when ranking a single task.
        let r = tree.best_ratio_through(0, 100.0).unwrap();
        assert!((r - 10.0 / 200.0).abs() < 1e-12);
    }
}
