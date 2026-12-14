//! The step loop performs no heap allocation (counting global allocator).
//! This file holds a single test so no other test thread allocates while
//! counting is on; counting is per thread anyway.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::atomic::{AtomicUsize, Ordering};

use dd_sim::{
    BasicEncoder, DefaultReward, ObsEncoder, Pcg32, Seed, compile, mask, random_legal, step,
    synthetic,
};

struct Counting;

static ALLOCS: AtomicUsize = AtomicUsize::new(0);
thread_local! {
    static ON: Cell<bool> = const { Cell::new(false) };
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if ON.with(Cell::get) {
            ALLOCS.fetch_add(1, Ordering::Relaxed);
        }
        // SAFETY: forwarded unchanged to the system allocator.
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: forwarded unchanged to the system allocator.
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        if ON.with(Cell::get) {
            ALLOCS.fetch_add(1, Ordering::Relaxed);
        }
        // SAFETY: forwarded unchanged to the system allocator.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static GLOBAL: Counting = Counting;

/// Synthetic content plus two generated traits, module switched on.
fn affliction_content() -> dd_sim::Content {
    const BUFFS: &str = r#"{"buffs": [
     {"id": "t_dodge_down", "stat_type": "combat_stat_add", "stat_sub_type": "defense_rating", "amount": -0.1},
     {"id": "t_maxhp_down", "stat_type": "combat_stat_multiply", "stat_sub_type": "max_hp", "amount": -0.1},
     {"id": "t_acc_up", "stat_type": "combat_stat_add", "stat_sub_type": "attack_rating", "amount": 0.1}]}"#;
    const TRAITS: &str = r#"{"traits": [
     {"id": "act_aff", "overstress_type": "affliction", "buff_ids": ["t_dodge_down", "t_maxhp_down"], "is_generated": true,
      "combat_start_turn_act_outs": [
        {"id": "bark_stress", "chance": 10, "data": {"number_value": 6}},
        {"id": "random_skill", "chance": 10}, {"id": "pass_turn", "chance": 8},
        {"id": "hurt_self", "chance": 5}, {"id": "mark_self", "chance": 5},
        {"id": "change_position", "chance": 5, "data": {"number_value": -1}},
        {"id": "attack_friendly", "chance": 3}, {"id": "mystery", "chance": 3},
        {"id": "nothing", "chance": 51}]},
     {"id": "act_vir", "overstress_type": "virtue", "buff_ids": ["t_acc_up"], "is_generated": true,
      "combat_start_turn_act_outs": [{"id": "heal_self", "chance": 25, "data": {"number_value": 10}}, {"id": "nothing", "chance": 75}]}
    ]}"#;
    let mut d = dd_data::Diagnostics::new();
    let mut g = synthetic::game_data();
    for b in dd_data::buffs::parse_buffs(BUFFS, &mut d) {
        g.buffs.insert(b.id.clone(), b);
    }
    for t in dd_data::traits::parse_traits(TRAITS, &mut d) {
        g.traits.insert(t.id.clone(), t);
    }
    let mut r = dd_sim::SimRules::fallback();
    r.affliction = dd_sim::affliction::AfflictionRules::enabled();
    r.virtue_chance = 0.5;
    dd_sim::Content::from_game_data(&g, r)
}

#[test]
fn step_reset_mask_and_encode_do_not_allocate() {
    let c = synthetic::content();
    let scs: Vec<_> = synthetic::scenarios()
        .iter()
        .map(|s| compile(&c, s, true).unwrap())
        .collect();
    // Mechanics fixture too (torch, horror, diseases, life links, weighted
    // summons, extra targets, conditional bonuses).
    let mc = synthetic::mechanics_content();
    let mscs: Vec<_> = synthetic::mechanics_scenarios()
        .iter()
        .map(|s| compile(&mc, s, true).unwrap())
        .collect();
    let enc = BasicEncoder;
    let mut obs = vec![0.0f32; enc.dim()];
    let reward = DefaultReward::default();
    let mut policy = Pcg32::new(1, 1);
    let mut steps = 0usize;

    ON.with(|on| on.set(true));
    for episode in 0..200u32 {
        let sc = &scs[episode as usize % scs.len()];
        let mut s = sc.spawn(
            &c,
            Seed {
                run: 9,
                env: 0,
                episode,
            },
        );
        while !s.outcome.is_over() {
            let a = random_legal(mask(&c, &s), &mut policy).unwrap();
            step(&c, &mut s, a, &reward).unwrap();
            enc.encode(&c, &s, &mut obs);
            steps += 1;
        }
    }
    for episode in 0..200u32 {
        let sc = &mscs[episode as usize % mscs.len()];
        let mut s = sc.spawn(
            &mc,
            Seed {
                run: 11,
                env: 0,
                episode,
            },
        );
        while !s.outcome.is_over() {
            let a = random_legal(mask(&mc, &s), &mut policy).unwrap();
            step(&mc, &mut s, a, &reward).unwrap();
            enc.encode(&mc, &s, &mut obs);
            steps += 1;
        }
    }
    ON.with(|on| on.set(false));
    // Affliction module switched ON (onset picks, act-outs, random skill,
    // heal, bark, move): heroes start at 92 stress so onsets happen.
    let ac = affliction_content();
    let mut asc = synthetic::scenarios().remove(0);
    for h in &mut asc.heroes {
        h.stress = 92;
    }
    asc.max_rounds = Some(30);
    let asc = compile(&ac, &asc, true).unwrap();
    let mut act_outs = 0u32;
    for episode in 0..100u32 {
        ON.with(|on| on.set(true));
        let mut s = asc.spawn(
            &ac,
            Seed {
                run: 15,
                env: 0,
                episode,
            },
        );
        while !s.outcome.is_over() {
            let a = random_legal(mask(&ac, &s), &mut policy).unwrap();
            step(&ac, &mut s, a, &reward).unwrap();
            enc.encode(&ac, &s, &mut obs);
            steps += 1;
        }
        ON.with(|on| on.set(false));
        act_outs += u32::from(s.affliction.counters.act_outs);
    }
    assert!(act_outs > 20, "act-outs with the module on: {act_outs}");
    // Supply items from effect data: inventory, targets, cures and buffs.
    let sc_content = synthetic::supply_content();
    let ssc = compile(&sc_content, &synthetic::mechanics_scenarios()[0], true).unwrap();
    let inv = |slot: u32, id: &str, count: u32| dd_sim::items::InventoryEntry {
        slot,
        id: id.into(),
        count,
    };
    let entries = [
        inv(0, "bandage", 3),
        inv(1, "antivenom", 2),
        inv(2, "medicinal_herbs", 2),
        inv(3, "holy_water", 2),
        inv(4, "dog_treats", 2),
        inv(5, "own_tonic", 2),
        inv(6, "torch", 2),
    ];
    let mut item_uses = 0usize;
    for episode in 0..100u32 {
        ON.with(|on| on.set(false));
        let mut s = ssc.spawn(
            &sc_content,
            Seed {
                run: 13,
                env: 0,
                episode,
            },
        );
        // `install` builds a report (allocates); the states it prepares are
        // what the counted loop plays.
        dd_sim::items::install(&sc_content, &mut s, &entries);
        for h in 0..4 {
            s.bleed[h][0] = dd_sim::state::Dot {
                amount: 2,
                rounds: 4,
            };
            s.blight[h][1] = dd_sim::state::Dot {
                amount: 1,
                rounds: 3,
            };
        }
        ON.with(|on| on.set(true));
        while !s.outcome.is_over() {
            let m = mask(&sc_content, &s);
            item_uses += usize::from(m >> dd_sim::ITEM_BASE != 0);
            let a = random_legal(m, &mut policy).unwrap();
            step(&sc_content, &mut s, a, &reward).unwrap();
            enc.encode(&sc_content, &s, &mut obs);
            steps += 1;
        }
    }
    ON.with(|on| on.set(false));

    assert!(item_uses > 100, "items were legal in {item_uses} decisions");
    assert!(steps > 2000, "{steps} steps");
    assert_eq!(
        ALLOCS.load(Ordering::Relaxed),
        0,
        "allocations in the step loop"
    );
}
