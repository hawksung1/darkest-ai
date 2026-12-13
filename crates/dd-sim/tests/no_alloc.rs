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
