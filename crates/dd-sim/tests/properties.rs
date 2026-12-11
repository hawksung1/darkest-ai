//! Invariants over many seeded random-legal episodes.

mod common;

use std::collections::{BTreeSet, HashSet};

use dd_core::{RankedAction, enforce_legal};
use dd_sim::action::{NUM_ACTIONS, PASS};
use dd_sim::state::{NO_SLOT, SIDE, SLOTS, flag};
use dd_sim::{
    BattleState, Content, DefaultReward, Outcome, ScriptedPolicy, Seed, legal_core_actions, mask,
    step, to_core_action,
};

fn check(c: &Content, s: &BattleState) {
    for slot in 0..SLOTS {
        if s.occupied(slot) {
            assert!(
                (0..=s.max_hp[slot]).contains(&s.hp[slot]),
                "hp {} / {}",
                s.hp[slot],
                s.max_hp[slot]
            );
            assert!((0..=c.rules.max_stress).contains(&s.stress[slot]));
            assert_eq!(s.has(slot, flag::HERO), slot < SIDE);
            if s.has(slot, flag::HERO) && s.hp[slot] == 0 {
                assert!(s.has(slot, flag::DEATHS_DOOR));
            }
        }
    }
    for side in 0..2 {
        let len = s.line_len[side] as usize;
        let line = &s.line[side][..len];
        let set: HashSet<u8> = line.iter().copied().collect();
        assert_eq!(set.len(), len, "lineup has duplicates");
        for &u in line {
            assert!(s.occupied(u as usize) && (u as usize) / SIDE == side);
        }
        let occupied = (side * SIDE..side * SIDE + SIDE)
            .filter(|&x| s.occupied(x))
            .count();
        assert_eq!(occupied, len, "every occupied slot is in the lineup");
        assert!(s.ranks_used(side) <= 4);
    }
    assert!(s.queue_len as usize <= s.queue.len());
    for &q in &s.queue[..s.queue_len as usize] {
        assert!((q as usize) < SLOTS);
    }
    let m = mask(c, s);
    match s.outcome {
        Outcome::Ongoing => {
            assert_ne!(s.actor, NO_SLOT);
            assert!(s.active(s.actor as usize) && s.has(s.actor as usize, flag::HERO));
            assert!(m != 0 && m & (1 << PASS) != 0, "mask never empty");
            assert!(s.active_count(0) > 0 && s.active_count(1) > 0);
        }
        _ => assert_eq!(m, 0),
    }
    assert!(s.round <= s.max_rounds + 1);
    // No fixture fight fills a unit with 12 battle-long buffs, so no buff
    // is ever dropped (review m-D of the 2026-12-11 re-review; the drop
    // path itself is tested in `review_fixes.rs`).
    assert_eq!(s.buffs_dropped, 0, "a buff was dropped");
}

#[test]
fn invariants_hold_over_random_play() {
    let mut outcomes = [0usize; 5];
    for (c, scs) in [
        common::setup(),
        common::setup_no_retreat(),
        common::setup_mechanics(),
    ] {
        for (i, sc) in scs.iter().enumerate() {
            for seed in 0..150 {
                let trace = common::random_episode(&c, sc, seed * 7 + i as u64);
                for s in &trace {
                    check(&c, s);
                }
                let last = trace.last().unwrap();
                outcomes[last.outcome as usize] += 1;
                assert!(last.outcome.is_over());
            }
        }
    }
    // Random play should see victories, defeats and retreats.
    assert!(
        outcomes[1] > 0 && outcomes[2] > 0 && outcomes[3] > 0,
        "{outcomes:?}"
    );
}

#[test]
fn turn_order_invariants() {
    let (c, scs) = common::setup_no_retreat();
    for sc in &scs {
        for seed in 0..50 {
            let trace = common::random_episode(&c, sc, seed);
            for w in trace.windows(2) {
                let (a, b) = (&w[0], &w[1]);
                if a.round == b.round && !b.outcome.is_over() {
                    assert_eq!(a.queue, b.queue, "queue fixed within a round");
                    assert!(b.queue_pos > a.queue_pos, "turns move forward");
                }
                assert!(b.round >= a.round);
            }
            for s in &trace {
                if s.outcome.is_over() {
                    continue;
                }
                let q = &s.queue[..s.queue_len as usize];
                // The acting hero is the queue entry just taken.
                assert!(s.queue_pos >= 1);
                assert_eq!(q[s.queue_pos as usize - 1], s.actor);
                // Heroes act at most once per round; monsters at most their
                // turns per round (synthetic max is 2).
                for slot in 0..SLOTS as u8 {
                    let n = q.iter().filter(|&&x| x == slot).count();
                    assert!(n <= if (slot as usize) < SIDE { 1 } else { 2 });
                }
            }
        }
    }
}

type OwnedKey = (
    String,
    std::collections::BTreeMap<String, dd_core::ParamValue>,
);

fn owned_key(a: &dd_core::Action) -> OwnedKey {
    let (k, p) = a.key();
    (k.to_owned(), p.clone())
}

#[test]
fn core_actions_agree_with_enforce_legal() {
    let (c, scs) = common::setup();
    let mut dropped = 0;
    for sc in &scs {
        for seed in 0..30 {
            for s in common::random_episode(&c, sc, seed) {
                if s.outcome.is_over() {
                    continue;
                }
                let legal = legal_core_actions(&c, &s);
                let m = mask(&c, &s);
                let masked: BTreeSet<_> = (0..NUM_ACTIONS as u8)
                    .filter(|a| m & (1 << a) != 0)
                    .map(|a| owned_key(&to_core_action(&c, &s, a)))
                    .collect();
                let ranked: Vec<RankedAction> = (0..NUM_ACTIONS as u8)
                    .map(|a| RankedAction::new(to_core_action(&c, &s, a), 1.0))
                    .collect();
                let kept: BTreeSet<_> = enforce_legal(ranked, &legal)
                    .iter()
                    .map(|r| owned_key(&r.action))
                    .collect();
                // Exactly the masked actions survive, as a set.
                assert_eq!(kept, masked);
                // Every illegal index whose core form differs from all legal
                // ones is dropped.
                for a in 0..NUM_ACTIONS as u8 {
                    if m & (1 << a) == 0 {
                        let key = owned_key(&to_core_action(&c, &s, a));
                        if !masked.contains(&key) {
                            assert!(!kept.contains(&key), "illegal {a} survived");
                            dropped += 1;
                        }
                    }
                }
            }
        }
    }
    assert!(dropped > 0, "illegal actions were exercised");
}

#[test]
fn scripted_policy_beats_random_play() {
    let (c, scs) = common::setup();
    let reward = DefaultReward::default();
    let mut scripted_wins = 0;
    let mut random_wins = 0;
    for (i, sc) in scs.iter().enumerate() {
        for seed in 0..100u64 {
            let mut s = sc.spawn(&c, Seed::single(seed + 1000 * i as u64));
            while !s.outcome.is_over() {
                let a = ScriptedPolicy.act(&c, &s).unwrap();
                step(&c, &mut s, a, &reward).unwrap();
            }
            scripted_wins += usize::from(s.outcome == Outcome::Victory);
            let t = common::random_episode(&c, sc, seed + 1000 * i as u64);
            random_wins += usize::from(t.last().unwrap().outcome == Outcome::Victory);
        }
    }
    assert!(
        scripted_wins > random_wins,
        "{scripted_wins} vs {random_wins}"
    );
}
