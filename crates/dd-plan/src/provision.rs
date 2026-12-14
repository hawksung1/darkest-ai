//! Provisioning arithmetic for the `prep` module (planner.md 5.2, A3).
//!
//! Pure functions, no I/O. Counts for each expedition length (short, medium,
//! long) come from a rule model whose sourced constants are named below and
//! whose unsourced inputs (steps per length, hunger checks, extra supplies,
//! the keep-light policy, shop prices) are **caller data**: when a caller
//! cannot supply one, the answer is [`Unresolved`], never a default (rule 3).
//!
//! Sources (second hand, `docs/research/rules-batch1-afflictions-light-food.md`
//! and `rules-batch1-curios-town-camp.md`): a torch adds 25 light
//! [verified-wiki]; light starts at 100 and drops per step (6 into a new area,
//! 7 under Stygian and Bloodmoon, 1 through an explored one) [verified-wiki];
//! camping refills light to 100 [verified-wiki]; firewood granted per length
//! is 1 medium, 2 long [verified-wiki], a short expedition has no camp
//! [rules-coverage]; camp meal food costs are half 2, full 4, feast 8
//! [verified-wiki]; a corridor meal costs 1 food per party member
//! [verified-wiki]. Everything else is policy and tagged [unverified].

use std::collections::BTreeMap;

use crate::campaign::Mode;
use crate::{Resolved, Unresolved};

/// Light a torch adds [verified-wiki: Torch].
pub const TORCH_LIGHT: u32 = 25;
/// Light at the start of an expedition and after a camp [verified-wiki].
pub const LIGHT_MAX: u32 = 100;

/// Expedition length of a quest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum QuestLength {
    /// Short expedition (no camp).
    Short,
    /// Medium expedition.
    Medium,
    /// Long expedition.
    Long,
}

impl QuestLength {
    /// All lengths, in order.
    pub const ALL: [QuestLength; 3] = [QuestLength::Short, QuestLength::Medium, QuestLength::Long];

    /// Stable short name (log key).
    pub fn as_str(self) -> &'static str {
        match self {
            QuestLength::Short => "short",
            QuestLength::Medium => "medium",
            QuestLength::Long => "long",
        }
    }

    /// Camps the expedition can afford: the firewood it grants (medium 1,
    /// long 2 [verified-wiki: Camping]; short has no camp [rules-coverage]).
    /// "Exhausting" (4 firewood) is not a length here: whether it is current
    /// is unverified (rules-coverage open item).
    pub fn camps(self) -> u32 {
        match self {
            QuestLength::Short => 0,
            QuestLength::Medium => 1,
            QuestLength::Long => 2,
        }
    }
}

/// Light lost per step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LightRules {
    /// Per step into a new area.
    pub new_area: u32,
    /// Per step through an explored area.
    pub explored: u32,
}

impl LightRules {
    /// Rules of a hard mode: 7 per new area under Stygian and Bloodmoon
    /// [verified-wiki: Light_Meter], 1 per explored step [verified-wiki].
    pub fn for_mode(_mode: Mode) -> Self {
        Self {
            new_area: 7,
            explored: 1,
        }
    }
}

/// Camp meal tier the plan budgets food for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CampMeal {
    /// Half ration, 2 food [verified-wiki].
    Half,
    /// Full ration, 4 food [verified-wiki].
    Full,
    /// Feast, 8 food [verified-wiki].
    Feast,
}

impl CampMeal {
    /// Food for one meal with a full party (no dead member discount, no
    /// Tapeworm: the party at embark is alive).
    pub fn food(self) -> u32 {
        match self {
            CampMeal::Half => 2,
            CampMeal::Full => 4,
            CampMeal::Feast => 8,
        }
    }
}

/// Per-length expedition profile. **All fields are caller data** (read from
/// the install or measured), none is a game constant known to this crate.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LengthProfile {
    /// Expected steps into new areas.
    pub new_area_steps: u32,
    /// Expected steps through explored areas.
    pub explored_steps: u32,
    /// Expected corridor hunger checks (the base rate is not sourced:
    /// rules-batch1 section 6 open item).
    pub hunger_checks: u32,
    /// Further supplies (shovels, keys, holy water, antivenom ...) by item id
    /// and count, from the dungeon's curio and obstacle tables.
    pub extras: BTreeMap<String, u32>,
}

/// Provisioning policy. **Placeholders, [unverified]**: the caller owns them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProvisionPolicy {
    /// Game id of the torch item.
    pub torch_item: String,
    /// Game id of the food item.
    pub food_item: String,
    /// Torches are bought so the light stays above this value between camps.
    pub keep_light_above: u32,
    /// Camp meal tier food is budgeted for.
    pub camp_meal: CampMeal,
    /// Spare food on top of the computed need.
    pub food_margin: u32,
}

/// One shop item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShopItem {
    /// Gold per unit.
    pub unit_price: u64,
    /// Units per inventory slot (a torch stack is 8 [verified-wiki: Torch]).
    pub stack: u32,
}

/// The provisioning shop as read from the screen or the data.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Shop {
    /// Items by game id.
    pub items: BTreeMap<String, ShopItem>,
    /// Inventory slots, when known (16 is [unverified], planner.md open
    /// question 9). `None`: the slot limit is not enforced and the plan says
    /// so (`ProvisionPlan::slots_enforced`).
    pub inventory_slots: Option<u32>,
}

/// One line of a provisioning plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProvisionLine {
    /// Item id.
    pub item: String,
    /// Units already in the cart or inventory.
    pub have: u32,
    /// Units the rule model wants in total.
    pub want: u32,
    /// Units to buy now (never more than the budget and slots allow).
    pub buy: u32,
    /// Gold per unit; `None` when the item is not in the shop (nothing is
    /// bought then, the price is unknown, never shown as 0).
    pub unit_price: Option<u64>,
    /// `buy * unit_price`.
    pub cost: u64,
    /// Units wanted but not bought (budget or slots).
    pub shortfall: u32,
}

/// A provisioning plan for one quest length.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProvisionPlan {
    /// Length the plan is for.
    pub length: QuestLength,
    /// Lines in priority order: torch, food, extras by item id.
    pub lines: Vec<ProvisionLine>,
    /// Sum of line costs; never above `budget`.
    pub total_cost: u64,
    /// Gold available for the purchase.
    pub budget: u64,
    /// Whether the slot limit was enforced.
    pub slots_enforced: bool,
}

impl ProvisionPlan {
    /// Every wanted unit is bought.
    pub fn is_complete(&self) -> bool {
        self.lines.iter().all(|l| l.shortfall == 0)
    }

    /// Unbought units over wanted-to-buy units, 0.0 when nothing is wanted.
    pub fn shortfall_fraction(&self) -> f64 {
        let short: u64 = self.lines.iter().map(|l| u64::from(l.shortfall)).sum();
        let need: u64 = self
            .lines
            .iter()
            .map(|l| u64::from(l.buy) + u64::from(l.shortfall))
            .sum();
        if need == 0 {
            0.0
        } else {
            short as f64 / need as f64
        }
    }

    /// Units to buy of `item` (0 when not in the plan).
    pub fn buy_of(&self, item: &str) -> u32 {
        self.lines
            .iter()
            .find(|l| l.item == item)
            .map_or(0, |l| l.buy)
    }
}

/// Everything one provisioning decision needs.
#[derive(Debug, Clone, Copy)]
pub struct ProvisionInput<'a> {
    /// Expedition length.
    pub length: QuestLength,
    /// Heroes in the party (food is per party member).
    pub party_size: u32,
    /// Light rules of the campaign mode.
    pub light: LightRules,
    /// Steps and extras of this length.
    pub profile: &'a LengthProfile,
    /// Policy placeholders.
    pub policy: &'a ProvisionPolicy,
    /// The shop.
    pub shop: &'a Shop,
    /// Units already in the cart, by item id.
    pub current: &'a BTreeMap<String, u32>,
    /// Gold available for the purchase (wallet minus any reserve).
    pub budget: u64,
}

fn div_ceil(a: u32, b: u32) -> u32 {
    a.div_ceil(b.max(1))
}

/// Torches needed: light is lost per step and refilled to 100 at each camp,
/// so the expedition is `camps + 1` segments with the loss split evenly
/// [approximated]; each segment buys torches for the part of its loss that
/// would take the light below `keep_light_above`.
pub fn torches_needed(
    length: QuestLength,
    light: LightRules,
    profile: &LengthProfile,
    keep_light_above: u32,
) -> u32 {
    let loss = profile
        .new_area_steps
        .saturating_mul(light.new_area)
        .saturating_add(profile.explored_steps.saturating_mul(light.explored));
    let segments = length.camps() + 1;
    let per_segment = div_ceil(loss, segments);
    let usable = LIGHT_MAX.saturating_sub(keep_light_above);
    let deficit = per_segment.saturating_sub(usable);
    div_ceil(deficit, TORCH_LIGHT).saturating_mul(segments)
}

/// Food needed: camp meals at the policy tier plus one food per party member
/// per corridor hunger check plus the margin.
pub fn food_needed(
    length: QuestLength,
    party_size: u32,
    profile: &LengthProfile,
    policy: &ProvisionPolicy,
) -> u32 {
    length
        .camps()
        .saturating_mul(policy.camp_meal.food())
        .saturating_add(profile.hunger_checks.saturating_mul(party_size))
        .saturating_add(policy.food_margin)
}

/// The provisioning plan for one length. [`Unresolved::MissingInput`] when an
/// item the model wants is not in the shop (its price is unknown, so the
/// wallet cannot be checked). The total never exceeds `budget`; wanted units
/// that do not fit stay in `shortfall`, in priority order (torch first).
pub fn provision_plan(input: &ProvisionInput<'_>) -> Resolved<ProvisionPlan> {
    let mut wants: Vec<(String, u32)> = vec![
        (
            input.policy.torch_item.clone(),
            torches_needed(
                input.length,
                input.light,
                input.profile,
                input.policy.keep_light_above,
            ),
        ),
        (
            input.policy.food_item.clone(),
            food_needed(input.length, input.party_size, input.profile, input.policy),
        ),
    ];
    for (item, n) in &input.profile.extras {
        if *item != input.policy.torch_item && *item != input.policy.food_item {
            wants.push((item.clone(), *n));
        }
    }

    let slots = input.shop.inventory_slots;
    // A cart item the shop does not list has an unknown stack size: the slots
    // it occupies cannot be counted, so the plan is unresolved (never 0 slots).
    let mut slots_left = match slots {
        None => None,
        Some(s) => {
            let mut used = 0u32;
            for (id, n) in input.current {
                let it = input
                    .shop
                    .items
                    .get(id)
                    .ok_or(Unresolved::MissingInput("shop.stack"))?;
                used = used.saturating_add(div_ceil(*n, it.stack));
            }
            Some(s.saturating_sub(used))
        }
    };
    let mut budget_left = input.budget;
    let mut lines = Vec::new();
    for (item, want) in wants {
        let have = input.current.get(&item).copied().unwrap_or(0);
        let to_buy = want.saturating_sub(have);
        if to_buy == 0 {
            let unit_price = input.shop.items.get(&item).map(|s| s.unit_price);
            lines.push(ProvisionLine {
                item,
                have,
                want,
                buy: 0,
                unit_price,
                cost: 0,
                shortfall: 0,
            });
            continue;
        }
        let shop_item = input
            .shop
            .items
            .get(&item)
            .ok_or(Unresolved::MissingInput("shop.prices"))?;
        let by_gold = budget_left
            .checked_div(shop_item.unit_price)
            .unwrap_or_else(|| u64::from(to_buy));
        let by_slots = match slots_left {
            // Largest `have + b` that fits the stacks already open plus the
            // free slots.
            Some(left) => {
                let stack = shop_item.stack.max(1);
                let cap = (div_ceil(have, stack) + left).saturating_mul(stack);
                u64::from(cap.saturating_sub(have))
            }
            None => u64::from(to_buy),
        };
        let buy = u64::from(to_buy).min(by_gold).min(by_slots) as u32;
        let cost = u64::from(buy) * shop_item.unit_price;
        budget_left -= cost;
        if let Some(left) = slots_left.as_mut() {
            let stack = shop_item.stack.max(1);
            let opened = div_ceil(have + buy, stack) - div_ceil(have, stack);
            *left = left.saturating_sub(opened);
        }
        lines.push(ProvisionLine {
            item,
            have,
            want,
            buy,
            unit_price: Some(shop_item.unit_price),
            cost,
            shortfall: to_buy - buy,
        });
    }
    let total_cost = lines.iter().map(|l| l.cost).sum();
    Ok(ProvisionPlan {
        length: input.length,
        lines,
        total_cost,
        budget: input.budget,
        slots_enforced: slots.is_some(),
    })
}

/// Counts for short, medium and long for one party size (the "short / medium
/// / long per quest" table of the A3 acceptance). A length without a profile
/// is `Err(MissingInput("provision.profile"))`, never a copy of another
/// length.
pub fn provision_table(
    party_size: u32,
    light: LightRules,
    profiles: &BTreeMap<QuestLength, LengthProfile>,
    policy: &ProvisionPolicy,
    shop: &Shop,
    current: &BTreeMap<String, u32>,
    budget: u64,
) -> BTreeMap<QuestLength, Resolved<ProvisionPlan>> {
    QuestLength::ALL
        .iter()
        .map(|&length| {
            let plan = match profiles.get(&length) {
                None => Err(Unresolved::MissingInput("provision.profile")),
                Some(profile) => provision_plan(&ProvisionInput {
                    length,
                    party_size,
                    light,
                    profile,
                    policy,
                    shop,
                    current,
                    budget,
                }),
            };
            (length, plan)
        })
        .collect()
}

#[cfg(test)]
pub(crate) mod fixtures {
    use super::*;

    pub fn policy() -> ProvisionPolicy {
        ProvisionPolicy {
            torch_item: "torch".into(),
            food_item: "food".into(),
            keep_light_above: 50,
            camp_meal: CampMeal::Full,
            food_margin: 2,
        }
    }

    pub fn shop() -> Shop {
        let mut items = BTreeMap::new();
        items.insert(
            "torch".to_string(),
            ShopItem {
                unit_price: 75,
                stack: 8,
            },
        );
        items.insert(
            "food".to_string(),
            ShopItem {
                unit_price: 10,
                stack: 12,
            },
        );
        items.insert(
            "shovel".to_string(),
            ShopItem {
                unit_price: 250,
                stack: 4,
            },
        );
        Shop {
            items,
            inventory_slots: Some(16),
        }
    }

    pub fn profiles() -> BTreeMap<QuestLength, LengthProfile> {
        let mut m = BTreeMap::new();
        for (len, new, exp, hunger) in [
            (QuestLength::Short, 4, 6, 1),
            (QuestLength::Medium, 9, 14, 2),
            (QuestLength::Long, 16, 24, 4),
        ] {
            let mut extras = BTreeMap::new();
            extras.insert("shovel".to_string(), 1);
            m.insert(
                len,
                LengthProfile {
                    new_area_steps: new,
                    explored_steps: exp,
                    hunger_checks: hunger,
                    extras,
                },
            );
        }
        m
    }
}

#[cfg(test)]
mod tests {
    use super::fixtures::*;
    use super::*;

    fn table(budget: u64) -> BTreeMap<QuestLength, Resolved<ProvisionPlan>> {
        provision_table(
            4,
            LightRules::for_mode(Mode::Stygian),
            &profiles(),
            &policy(),
            &shop(),
            &BTreeMap::new(),
            budget,
        )
    }

    #[test]
    fn counts_grow_with_length_and_hand_arithmetic_holds() {
        let t = table(100_000);
        let short = t[&QuestLength::Short].as_ref().unwrap();
        let medium = t[&QuestLength::Medium].as_ref().unwrap();
        let long = t[&QuestLength::Long].as_ref().unwrap();
        // Short: loss 4*7+6 = 34, usable 50, no deficit -> 0 torches;
        // food 0 + 1*4 + 2 = 6.
        assert_eq!(short.buy_of("torch"), 0);
        assert_eq!(short.buy_of("food"), 6);
        // Medium: loss 9*7+14 = 77, 2 segments -> 39 each, no deficit;
        // food 1*4 + 2*4 + 2 = 14.
        assert_eq!(medium.buy_of("torch"), 0);
        assert_eq!(medium.buy_of("food"), 14);
        // Long: loss 16*7+24 = 136, 3 segments -> 46 each, no deficit;
        // food 2*4 + 4*4 + 2 = 26.
        assert_eq!(long.buy_of("torch"), 0);
        assert_eq!(long.buy_of("food"), 26);
        assert!(short.buy_of("food") < medium.buy_of("food"));
        assert!(medium.buy_of("food") < long.buy_of("food"));
        for p in [short, medium, long] {
            assert!(p.is_complete());
            assert_eq!(p.buy_of("shovel"), 1);
            assert!(p.total_cost <= p.budget);
        }
    }

    #[test]
    fn torch_deficit_is_computed_per_segment() {
        let profile = LengthProfile {
            new_area_steps: 20,
            explored_steps: 10,
            ..LengthProfile::default()
        };
        let light = LightRules::for_mode(Mode::Stygian);
        // Short: loss 150, usable 50, deficit 100 -> 4 torches.
        assert_eq!(torches_needed(QuestLength::Short, light, &profile, 50), 4);
        // Medium: 2 segments of 75, deficit 25 each -> 1 torch each.
        assert_eq!(torches_needed(QuestLength::Medium, light, &profile, 50), 2);
        // Keeping the light above 0 means the whole 100 is usable.
        assert_eq!(torches_needed(QuestLength::Short, light, &profile, 0), 2);
    }

    #[test]
    fn never_buys_above_the_wallet_and_reports_the_shortfall() {
        let mut p = profiles();
        p.get_mut(&QuestLength::Long).unwrap().new_area_steps = 40;
        let t = provision_table(
            4,
            LightRules::for_mode(Mode::Stygian),
            &p,
            &policy(),
            &shop(),
            &BTreeMap::new(),
            200,
        );
        let long = t[&QuestLength::Long].as_ref().unwrap();
        assert!(long.total_cost <= 200);
        assert!(!long.is_complete());
        // Priority order: the torch line is filled before food.
        let torch = &long.lines[0];
        assert_eq!(torch.item, "torch");
        assert_eq!(torch.buy, 2); // 2 * 75 = 150 of 200
        assert_eq!(torch.shortfall, torch.want - 2);
        assert!(long.shortfall_fraction() > 0.0);
    }

    #[test]
    fn zero_budget_buys_nothing() {
        let t = table(0);
        for len in QuestLength::ALL {
            let p = t[&len].as_ref().unwrap();
            assert_eq!(p.total_cost, 0);
            assert!(p.lines.iter().all(|l| l.buy == 0));
        }
    }

    #[test]
    fn missing_profile_or_price_is_unresolved_not_defaulted() {
        let mut p = profiles();
        p.remove(&QuestLength::Medium);
        let t = provision_table(
            4,
            LightRules::for_mode(Mode::Stygian),
            &p,
            &policy(),
            &shop(),
            &BTreeMap::new(),
            1000,
        );
        assert_eq!(
            t[&QuestLength::Medium],
            Err(Unresolved::MissingInput("provision.profile"))
        );
        assert!(t[&QuestLength::Short].is_ok());

        let mut s = shop();
        s.items.remove("food");
        let t = provision_table(
            4,
            LightRules::for_mode(Mode::Stygian),
            &profiles(),
            &policy(),
            &s,
            &BTreeMap::new(),
            1000,
        );
        assert_eq!(
            t[&QuestLength::Short],
            Err(Unresolved::MissingInput("shop.prices"))
        );
    }

    #[test]
    fn unknown_cart_item_is_unresolved_when_slots_are_enforced() {
        let mut cart = BTreeMap::new();
        cart.insert("mystery_item".to_string(), 3);
        let run = |slots: Option<u32>, shop_items: &Shop| {
            let mut s = shop_items.clone();
            s.inventory_slots = slots;
            provision_plan(&ProvisionInput {
                length: QuestLength::Short,
                party_size: 4,
                light: LightRules::for_mode(Mode::Stygian),
                profile: &profiles()[&QuestLength::Short],
                policy: &policy(),
                shop: &s,
                current: &cart,
                budget: 1000,
            })
        };
        assert_eq!(
            run(Some(16), &shop()),
            Err(Unresolved::MissingInput("shop.stack"))
        );
        // Slots not enforced: the plan says so and still resolves.
        assert!(!run(None, &shop()).unwrap().slots_enforced);
    }

    #[test]
    fn nothing_to_buy_for_an_unlisted_item_shows_no_price() {
        // The shop lists no shovel, the cart already holds enough of it.
        let mut s = shop();
        s.items.remove("shovel");
        s.inventory_slots = None;
        let mut p = profiles();
        p.get_mut(&QuestLength::Short)
            .unwrap()
            .extras
            .insert("shovel".into(), 1);
        let mut cart = BTreeMap::new();
        cart.insert("shovel".to_string(), 1);
        let plan = provision_plan(&ProvisionInput {
            length: QuestLength::Short,
            party_size: 4,
            light: LightRules::for_mode(Mode::Stygian),
            profile: &p[&QuestLength::Short],
            policy: &policy(),
            shop: &s,
            current: &cart,
            budget: 1000,
        })
        .unwrap();
        let l = plan.lines.iter().find(|l| l.item == "shovel").unwrap();
        assert_eq!((l.buy, l.unit_price), (0, None));
    }

    #[test]
    fn items_in_the_cart_reduce_the_purchase() {
        let mut cart = BTreeMap::new();
        cart.insert("food".to_string(), 4);
        let plan = provision_plan(&ProvisionInput {
            length: QuestLength::Short,
            party_size: 4,
            light: LightRules::for_mode(Mode::Stygian),
            profile: &profiles()[&QuestLength::Short],
            policy: &policy(),
            shop: &shop(),
            current: &cart,
            budget: 1000,
        })
        .unwrap();
        let food = plan.lines.iter().find(|l| l.item == "food").unwrap();
        assert_eq!((food.have, food.want, food.buy), (4, 6, 2));
    }

    #[test]
    fn slot_limit_trims_the_lowest_priority_items() {
        let mut s = shop();
        s.inventory_slots = Some(1);
        let mut p = profiles();
        p.get_mut(&QuestLength::Short).unwrap().new_area_steps = 20;
        let plan = provision_plan(&ProvisionInput {
            length: QuestLength::Short,
            party_size: 4,
            light: LightRules::for_mode(Mode::Stygian),
            profile: &p[&QuestLength::Short],
            policy: &policy(),
            shop: &s,
            current: &BTreeMap::new(),
            budget: 100_000,
        })
        .unwrap();
        assert!(plan.slots_enforced);
        // Torches (3 needed) fill the single slot; food and the shovel get none.
        assert_eq!(plan.buy_of("torch"), plan.lines[0].want);
        assert_eq!(plan.buy_of("food"), 0);
        assert!(!plan.is_complete());
    }

    #[test]
    fn total_never_exceeds_budget_over_random_inputs() {
        let mut rng = dd_sim::rng::Pcg32::new(7, 11);
        let prof = profiles();
        for _ in 0..500 {
            let budget = u64::from(rng.below(3000));
            let party = 1 + rng.below(4);
            let mut sh = shop();
            sh.inventory_slots = [None, Some(16), Some(3)][rng.below(3) as usize];
            sh.items.get_mut("torch").unwrap().unit_price = u64::from(rng.below(200));
            let t = provision_table(
                party,
                LightRules::for_mode(Mode::Bloodmoon),
                &prof,
                &policy(),
                &sh,
                &BTreeMap::new(),
                budget,
            );
            for plan in t.values().map(|p| p.as_ref().unwrap()) {
                assert!(plan.total_cost <= budget);
                assert_eq!(
                    plan.total_cost,
                    plan.lines
                        .iter()
                        .map(|l| l.buy as u64 * l.unit_price.unwrap_or(0))
                        .sum::<u64>()
                );
                for l in &plan.lines {
                    assert!(l.buy + l.shortfall == l.want.saturating_sub(l.have));
                }
            }
        }
    }
}
