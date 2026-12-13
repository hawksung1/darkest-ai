//! Dungeon walking policy v0 (design `docs/design/dungeon-walk.md` 4): a
//! pure function from a [`WalkSnapshot`] to the next click target and its
//! percent. No I/O, no clock, no randomness: the same snapshot always gives
//! the same plan (so the badge never flickers).
//!
//! Policy: objective first, otherwise the nearest unexplored area. Retreat
//! rules, traps, curios, light and hero health are **not** considered (later
//! phases); the plan says so in its notes.
//!
//! The percent follows `docs/design/hud-scoring.md` 4 in its degenerate form:
//! candidates whose remaining path cost is equal to the best one share the
//! probability equally, all others get 0, so the numbers sum to 100 %. This
//! is a rule, not a simulation: nothing here estimates the value of a route.
//!
//! Everything about what `knowledge` means is **[unverified]**
//! (`KNOWLEDGE_EXPLORED`); a wrong reading makes the walker visit an area
//! twice or skip one, it cannot make a click legal that the gates refuse.

use dd_save::views::{AreaKind, WalkArea, WalkSnapshot};

/// `knowledge` value of an area the party has been through **[unverified]**:
/// in the one real fixture every area the party must have crossed (entrance,
/// current hallway, the hallways between them) stores 3, and the areas that
/// show 1 are the ones not on the walked path. Value 2 never appears.
pub const KNOWLEDGE_EXPLORED: i32 = 3;
/// At most this many candidates are returned (a room has 8 door slots).
pub const MAX_CANDIDATES: usize = 8;

/// What the walker is trying to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Objective {
    /// Visit every visible, not yet explored area, nearest first.
    ExploreFrontier,
    /// Go to the quest's final room (boss quests **[unverified]**: only
    /// `quest_type` `kill_monster` is treated this way).
    ReachFinalRoom,
}

/// Why there is no plan.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoWalk {
    /// The raid says a battle is running: walking is not a choice now.
    InBattle,
    /// The party position is unknown or not on the map.
    PositionUnknown,
    /// The map lists no area.
    MapUnreadable,
    /// Nothing visible is left to explore and the objective needs no walking
    /// (the next screen is the quest end or the boss).
    NothingToDo,
    /// A target exists but no visible path leads to it.
    Unreachable,
}

impl NoWalk {
    /// Stable name for logs and heartbeat fields.
    pub fn name(self) -> &'static str {
        match self {
            NoWalk::InBattle => "in_battle",
            NoWalk::PositionUnknown => "position_unknown",
            NoWalk::MapUnreadable => "map_unreadable",
            NoWalk::NothingToDo => "nothing_to_do",
            NoWalk::Unreachable => "unreachable",
        }
    }
}

/// One thing the party could click on the map now: an area next to it.
#[derive(Clone, Debug, PartialEq)]
pub struct WalkCandidate {
    /// Area id.
    pub area: i32,
    /// Area key (`rooB`, `coBF`); a game identifier.
    pub name: String,
    /// Path cost from this area to the target, both included (tiles walked).
    pub cost: u32,
    /// Probability that this is the click to make now; sums to 1.
    pub prob: f32,
}

/// The decision: where to go and which neighbor to click first.
#[derive(Clone, Debug, PartialEq)]
pub struct WalkPlan {
    pub objective: Objective,
    /// The area the walker is heading for.
    pub target: i32,
    pub target_name: String,
    /// Best first (probability, then cost, then id); at most
    /// [`MAX_CANDIDATES`].
    pub candidates: Vec<WalkCandidate>,
    /// The quest type asked for an objective this policy does not model, so
    /// it explores instead.
    pub objective_unmodeled: bool,
}

fn visible(a: &WalkArea) -> bool {
    a.knowledge.is_some_and(|k| k >= 1)
}

fn frontier(a: &WalkArea) -> bool {
    visible(a) && a.knowledge != Some(KNOWLEDGE_EXPLORED)
}

fn weight(a: &WalkArea) -> u32 {
    u32::try_from(a.tiles.len()).unwrap_or(u32::MAX).max(1)
}

/// Cheapest path costs from `start` to every visible area, never entering
/// `blocked`; the cost counts the weight of every area on the path, `start`
/// and the end included. Ties are not an issue: only the costs are returned.
fn costs_from(s: &WalkSnapshot, start: i32, blocked: i32) -> Vec<(i32, u32)> {
    let mut best: Vec<(i32, u32)> = Vec::new();
    let mut open: Vec<(i32, u32)> = Vec::new();
    let Some(first) = s.area(start).filter(|a| visible(a)) else {
        return best;
    };
    open.push((start, weight(first)));
    while let Some(pos) = (0..open.len()).min_by_key(|&i| (open[i].1, open[i].0)) {
        let (id, cost) = open.swap_remove(pos);
        if best.iter().any(|b| b.0 == id) {
            continue;
        }
        best.push((id, cost));
        for n in s.neighbors(id) {
            if n == blocked || best.iter().any(|b| b.0 == n) {
                continue;
            }
            if let Some(a) = s.area(n).filter(|a| visible(a)) {
                open.push((n, cost.saturating_add(weight(a))));
            }
        }
    }
    best
}

fn name_of(s: &WalkSnapshot, id: i32) -> String {
    s.area(id).map(|a| a.name.clone()).unwrap_or_default()
}

/// The walking decision for `s`. See the module docs for the policy.
pub fn plan(s: &WalkSnapshot) -> Result<WalkPlan, NoWalk> {
    if s.areas.is_empty() {
        return Err(NoWalk::MapUnreadable);
    }
    let here = s.here.ok_or(NoWalk::PositionUnknown)?.area;
    if s.in_battle == Some(true) {
        return Err(NoWalk::InBattle);
    }
    // Clickable neighbors, each with the cost to every area beyond it.
    let starts: Vec<(i32, Vec<(i32, u32)>)> = s
        .neighbors(here)
        .into_iter()
        .filter(|&n| s.area(n).is_some_and(visible))
        .map(|n| (n, costs_from(s, n, here)))
        .collect();
    let best_cost = |target: i32| -> Option<u32> {
        starts
            .iter()
            .filter_map(|(_, c)| c.iter().find(|x| x.0 == target).map(|x| x.1))
            .min()
    };

    // Objective first.
    let boss_quest = s.quest_type.as_deref() == Some("kill_monster");
    let mut objective = Objective::ExploreFrontier;
    let mut target = None;
    if boss_quest && let Some(r) = s.final_room.filter(|&r| r != here) {
        if s.area(r).is_some_and(visible) && best_cost(r).is_some() {
            objective = Objective::ReachFinalRoom;
            target = Some(r);
        }
    } else if boss_quest && s.final_room == Some(here) {
        return Err(NoWalk::NothingToDo);
    }
    let objective_unmodeled =
        !boss_quest && s.quest_type.as_deref().is_some_and(|t| t != "explore");

    // Otherwise the nearest unexplored area; rooms before hallways, then id.
    if target.is_none() {
        let mut any = false;
        let mut pick: Option<(u32, u8, i32)> = None;
        for a in s.areas.iter().filter(|a| a.id != here && frontier(a)) {
            any = true;
            if let Some(c) = best_cost(a.id) {
                let rank = u8::from(a.kind != Some(AreaKind::Room));
                let key = (c, rank, a.id);
                if pick.is_none_or(|p| key < p) {
                    pick = Some(key);
                }
            }
        }
        match pick {
            Some((_, _, id)) => target = Some(id),
            None if any => return Err(NoWalk::Unreachable),
            None => return Err(NoWalk::NothingToDo),
        }
    }
    let target = target.ok_or(NoWalk::NothingToDo)?;

    let mut cands: Vec<(i32, u32)> = starts
        .iter()
        .filter_map(|(n, c)| c.iter().find(|x| x.0 == target).map(|x| (*n, x.1)))
        .collect();
    cands.sort_by_key(|&(id, c)| (c, id));
    cands.truncate(MAX_CANDIDATES);
    let best = cands.first().map(|c| c.1).ok_or(NoWalk::Unreachable)?;
    let tied = cands.iter().filter(|c| c.1 == best).count();
    let candidates = cands
        .into_iter()
        .map(|(id, cost)| WalkCandidate {
            area: id,
            name: name_of(s, id),
            cost,
            prob: if cost == best { 1.0 / tied as f32 } else { 0.0 },
        })
        .collect();
    Ok(WalkPlan {
        objective,
        target,
        target_name: name_of(s, target),
        candidates,
        objective_unmodeled,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use dd_save::views::{WalkLink, WalkPosition, WalkTile};

    fn tile() -> WalkTile {
        WalkTile {
            name: "tile0".into(),
            knowledge: None,
            content: None,
            trap: None,
            curio_prop: None,
            map_pos: None,
        }
    }

    /// `(id, name, kind, knowledge, tile count)`; links are `(from, to)`.
    type Spec = (i32, &'static str, AreaKind, Option<i32>, usize);

    fn snap(specs: &[Spec], links: &[(i32, i32)], here: i32) -> WalkSnapshot {
        WalkSnapshot {
            areas: specs
                .iter()
                .map(|&(id, name, kind, knowledge, n)| WalkArea {
                    id,
                    name: name.into(),
                    kind: Some(kind),
                    knowledge,
                    tiles: vec![tile(); n],
                    links: links
                        .iter()
                        .filter(|l| l.0 == id)
                        .enumerate()
                        .map(|(i, l)| WalkLink {
                            door: i as u32,
                            to: l.1,
                            tile_to: Some(0),
                        })
                        .collect(),
                })
                .collect(),
            entrance: Some(1),
            final_room: None,
            here: Some(WalkPosition {
                area: here,
                tile: Some(0),
            }),
            in_battle: Some(false),
            goal_ids: Some(vec!["explore_all_rooms".into()]),
            quest_type: Some("explore".into()),
            dungeon: Some("warrens".into()),
            torchlight: None,
            issues: Vec::new(),
        }
    }

    use AreaKind::{Hallway as H, Room as R};

    /// A(3) -h1(3)- B(1): the party in A, B unexplored.
    fn line() -> WalkSnapshot {
        snap(
            &[
                (1, "rooA", R, Some(3), 1),
                (2, "coAB", H, Some(3), 5),
                (3, "rooB", R, Some(1), 1),
            ],
            &[(1, 2), (3, 2)],
            1,
        )
    }

    fn probs(p: &WalkPlan) -> Vec<(i32, f32)> {
        p.candidates.iter().map(|c| (c.area, c.prob)).collect()
    }

    #[test]
    fn walks_into_the_hallway_towards_the_unexplored_room() {
        let p = plan(&line()).unwrap();
        assert_eq!(
            (p.objective, p.target, p.target_name.as_str()),
            (Objective::ExploreFrontier, 3, "rooB")
        );
        assert_eq!(probs(&p), vec![(2, 1.0)]);
        assert_eq!(p.candidates[0].cost, 6, "hallway 5 tiles plus the room");
    }

    #[test]
    fn in_a_hallway_only_the_side_with_the_goal_gets_the_percent() {
        let s = snap(
            &[
                (1, "rooA", R, Some(3), 1),
                (2, "coAB", H, Some(3), 5),
                (3, "rooB", R, Some(1), 1),
            ],
            &[(1, 2), (3, 2)],
            2,
        );
        let p = plan(&s).unwrap();
        assert_eq!(probs(&p), vec![(3, 1.0)]);
    }

    #[test]
    fn equal_costs_split_the_probability_and_the_sum_is_one() {
        // Room X in the middle with two equal unexplored branches and one
        // explored dead end.
        let s = snap(
            &[
                (1, "rooX", R, Some(3), 1),
                (2, "coXA", H, Some(3), 5),
                (3, "rooA", R, Some(1), 1),
                (4, "coXB", H, Some(3), 5),
                (5, "rooB", R, Some(1), 1),
                (6, "coXC", H, Some(3), 5),
                (7, "rooC", R, Some(3), 1),
            ],
            &[(1, 2), (3, 2), (1, 4), (5, 4), (1, 6), (7, 6)],
            1,
        );
        let p = plan(&s).unwrap();
        // Both unexplored rooms cost 6 tiles; the lower id is the target,
        // and only the hallway leading to it is a candidate.
        let got = probs(&p);
        assert_eq!(got, vec![(2, 1.0)], "{got:?}");
        assert_eq!(p.target, 3);
        // Two candidates really tie when both hallways lead to the target.
        let tie = snap(
            &[
                (1, "rooX", R, Some(3), 1),
                (2, "coA", H, Some(3), 5),
                (3, "coB", H, Some(3), 5),
                (4, "rooT", R, Some(1), 1),
            ],
            &[(1, 2), (1, 3), (4, 2), (4, 3)],
            1,
        );
        let t = plan(&tie).unwrap();
        assert_eq!(probs(&t), vec![(2, 0.5), (3, 0.5)]);
        let sum: f32 = t.candidates.iter().map(|c| c.prob).sum();
        assert!((sum - 1.0).abs() < 1e-6);
    }

    #[test]
    fn a_longer_branch_gets_zero_but_is_listed() {
        let s = snap(
            &[
                (1, "rooX", R, Some(3), 1),
                (2, "coA", H, Some(3), 2),
                (3, "coB", H, Some(3), 5),
                (4, "rooT", R, Some(1), 1),
            ],
            &[(1, 2), (1, 3), (4, 2), (4, 3)],
            1,
        );
        let p = plan(&s).unwrap();
        assert_eq!(probs(&p), vec![(2, 1.0), (3, 0.0)]);
    }

    #[test]
    fn the_nearest_by_tiles_wins_not_the_fewest_hops() {
        // Near: X -long hallway(9)- N. Far: X -short(1)- Y(explored) -short(1)- F.
        let s = snap(
            &[
                (1, "rooX", R, Some(3), 1),
                (2, "coXN", H, Some(3), 9),
                (3, "rooN", R, Some(1), 1),
                (4, "coXY", H, Some(3), 1),
                (5, "rooY", R, Some(3), 1),
                (6, "coYF", H, Some(3), 1),
                (7, "rooF", R, Some(1), 1),
            ],
            &[(1, 2), (3, 2), (1, 4), (5, 4), (5, 6), (7, 6)],
            1,
        );
        let p = plan(&s).unwrap();
        assert_eq!(p.target, 7, "4 tiles beat 10");
        assert_eq!(probs(&p)[0], (4, 1.0));
    }

    #[test]
    fn rooms_come_before_hallways_at_equal_cost_then_lower_id() {
        let s = snap(
            &[
                (1, "rooX", R, Some(3), 1),
                (9, "coH", H, Some(1), 1),
                (4, "rooR", R, Some(1), 1),
            ],
            &[(1, 9), (1, 4)],
            1,
        );
        assert_eq!(plan(&s).unwrap().target, 4);
    }

    #[test]
    fn hidden_areas_are_never_candidates_or_path_nodes() {
        // The only path to the unexplored room runs through a hidden hallway.
        let s = snap(
            &[
                (1, "rooA", R, Some(3), 1),
                (2, "coAB", H, Some(0), 5),
                (3, "rooB", R, Some(1), 1),
            ],
            &[(1, 2), (3, 2)],
            1,
        );
        assert_eq!(plan(&s), Err(NoWalk::Unreachable));
        let none = snap(
            &[
                (1, "rooA", R, Some(3), 1),
                (2, "coAB", H, None, 5),
                (3, "rooB", R, Some(1), 1),
            ],
            &[(1, 2), (3, 2)],
            1,
        );
        assert_eq!(plan(&none), Err(NoWalk::Unreachable));
    }

    #[test]
    fn everything_explored_means_nothing_to_do() {
        let s = snap(
            &[
                (1, "rooA", R, Some(3), 1),
                (2, "coAB", H, Some(3), 5),
                (3, "rooB", R, Some(3), 1),
            ],
            &[(1, 2), (3, 2)],
            1,
        );
        assert_eq!(plan(&s), Err(NoWalk::NothingToDo));
    }

    #[test]
    fn battle_unknown_position_and_empty_map_give_no_plan() {
        let mut s = line();
        s.in_battle = Some(true);
        assert_eq!(plan(&s), Err(NoWalk::InBattle));
        let mut s = line();
        s.here = None;
        assert_eq!(plan(&s), Err(NoWalk::PositionUnknown));
        let mut s = line();
        s.areas.clear();
        assert_eq!(plan(&s), Err(NoWalk::MapUnreadable));
        // An unknown battle flag is not a battle: the position and the map
        // decide (the HUD gate checks the screen separately).
        let mut s = line();
        s.in_battle = None;
        assert!(plan(&s).is_ok());
    }

    #[test]
    fn a_boss_quest_goes_to_the_final_room_first() {
        let mut s = snap(
            &[
                (1, "rooA", R, Some(3), 1),
                (2, "coAB", H, Some(3), 5),
                (3, "rooB", R, Some(1), 1),
                (4, "coAF", H, Some(1), 5),
                (5, "rooF", R, Some(1), 1),
            ],
            &[(1, 2), (3, 2), (1, 4), (5, 4)],
            1,
        );
        s.quest_type = Some("kill_monster".into());
        s.final_room = Some(5);
        let p = plan(&s).unwrap();
        assert_eq!((p.objective, p.target), (Objective::ReachFinalRoom, 5));
        assert_eq!(probs(&p), vec![(4, 1.0)]);
        // Standing in the final room: the boss is a combat decision.
        s.here = Some(WalkPosition {
            area: 5,
            tile: Some(0),
        });
        assert_eq!(plan(&s), Err(NoWalk::NothingToDo));
        // A final room the party cannot see yet: explore instead.
        s.here = Some(WalkPosition {
            area: 1,
            tile: Some(0),
        });
        s.areas[4].knowledge = Some(0);
        let q = plan(&s).unwrap();
        assert_eq!(q.objective, Objective::ExploreFrontier);
    }

    #[test]
    fn an_unmodeled_quest_type_explores_and_says_so() {
        let mut s = line();
        s.quest_type = Some("gather".into());
        let p = plan(&s).unwrap();
        assert!(p.objective_unmodeled);
        assert_eq!(p.objective, Objective::ExploreFrontier);
        assert!(!plan(&line()).unwrap().objective_unmodeled);
    }

    #[test]
    fn the_plan_is_deterministic() {
        let s = line();
        assert_eq!(plan(&s), plan(&s));
    }

    #[test]
    fn real_fixture_plan_is_well_formed() {
        let dir = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../dd-save/tests/fixtures/upstream/profile1/"
        );
        let map = dd_save::Document::read(std::path::Path::new(&format!("{dir}persist.map.json")))
            .unwrap();
        let raid =
            dd_save::Document::read(std::path::Path::new(&format!("{dir}persist.raid.json")))
                .unwrap();
        let mut s = WalkSnapshot::new(
            &dd_save::views::MapView::new(&map).unwrap(),
            &dd_save::views::RaidView::new(&raid).unwrap(),
        );
        // The fixture was saved in the middle of a battle: no walking.
        assert_eq!(plan(&s), Err(NoWalk::InBattle));
        s.in_battle = Some(false);
        let p = plan(&s).unwrap();
        let sum: f32 = p.candidates.iter().map(|c| c.prob).sum();
        assert!((sum - 1.0).abs() < 1e-6, "{p:?}");
        let target = s.area(p.target).unwrap();
        assert!(frontier(target), "{}", target.name);
        // Every candidate is next to the party.
        let here = s.here.unwrap().area;
        for c in &p.candidates {
            assert!(s.neighbors(here).contains(&c.area));
        }
    }
}
