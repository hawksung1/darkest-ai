//! [`WalkSnapshot`]: an owned, read-only picture of the dungeon walk state,
//! joined from `persist.map.json` ([`MapView`]) and `persist.raid.json`
//! ([`RaidView`]): the areas (rooms and hallways) with the doors that connect
//! them, where the party stands, what the party knows of each area, and the
//! quest goal fields.
//!
//! Rules (same as every view): an absent or mistyped field is `None`, nothing
//! is defaulted (CLAUDE.md rule 3); numbers whose meaning is undocumented
//! (`knowledge`, tile `content`, `trap`) are carried as stored. Doors that
//! point at no area of the map (the game writes a sentinel hash for unused
//! doors) are dropped from the links and never invented.
//!
//! What this view cannot say, on purpose: whether an area has been visited
//! (the meaning of `knowledge` 1 and 3 is **[unverified]**; the planner owns
//! that interpretation), where an area is drawn on the screen (needs the
//! calibration in `docs/design/dungeon-walk.md` 6), and what a tile's
//! `content` code means.

use super::{AreaView, MapView, RaidView};

/// What kind of area, from the static `kind` number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AreaKind {
    /// `kind` 0 (every `roo*` area of the fixture).
    Room,
    /// `kind` 1 (every `co*` area of the fixture).
    Hallway,
    /// Any other stored number, kept as is.
    Other(i32),
}

impl AreaKind {
    fn from_stored(kind: i32) -> AreaKind {
        match kind {
            0 => AreaKind::Room,
            1 => AreaKind::Hallway,
            other => AreaKind::Other(other),
        }
    }
}

/// One tile of an area, numbers as stored.
#[derive(Clone, Debug, PartialEq)]
pub struct WalkTile {
    /// The tile key (`tile0`, ...).
    pub name: String,
    /// Dynamic `knowledge`.
    pub knowledge: Option<i32>,
    /// Dynamic `content` (undocumented code).
    pub content: Option<i32>,
    /// Dynamic `trap` (a name hash; 0 when none, per the fixture).
    pub trap: Option<i32>,
    /// Dynamic `curio_prop` (a name hash; 0 when none).
    pub curio_prop: Option<i32>,
    /// Static `mappos` `[x, y]` on the map grid.
    pub map_pos: Option<(f32, f32)>,
}

/// A door of an area that points at another area of the same map.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WalkLink {
    /// The number in the door key (`door3` is 3).
    pub door: u32,
    /// Id of the area the door leads to (exists in [`WalkSnapshot::areas`]).
    pub to: i32,
    /// Target tile index in that area, as stored.
    pub tile_to: Option<i32>,
}

/// A room or hallway.
#[derive(Clone, Debug, PartialEq)]
pub struct WalkArea {
    /// The id that `in_area`, doors and `entrance_id` use.
    pub id: i32,
    /// The key in the file (`rooB`, `coBC`). A game identifier, not player text.
    pub name: String,
    /// `None` when the static `kind` is missing.
    pub kind: Option<AreaKind>,
    /// Dynamic `knowledge` of the whole area, as stored.
    pub knowledge: Option<i32>,
    pub tiles: Vec<WalkTile>,
    /// Doors that resolve to an area of this map, in door order.
    pub links: Vec<WalkLink>,
}

/// Where the party stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WalkPosition {
    /// `in_area`; an id of [`WalkSnapshot::areas`].
    pub area: i32,
    /// `areatile`.
    pub tile: Option<i32>,
}

/// Why a field of the snapshot is `None` or a part is missing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WalkIssue {
    /// The map lists no area (wrong file, or not in a dungeon).
    NoAreas,
    /// An area has no readable static `id` and was left out.
    AreaWithoutId,
    /// Two areas share an id; the later one was left out.
    DuplicateAreaId,
    /// The raid's `in_area` is missing or not an area of the map.
    PositionUnknown,
}

/// The walk state at one moment of the two files.
#[derive(Clone, Debug, PartialEq)]
pub struct WalkSnapshot {
    pub areas: Vec<WalkArea>,
    /// `map.entrance_id` when it names an area of the map.
    pub entrance: Option<i32>,
    /// `map.final_room_id` when it names an area of the map (an explore quest
    /// stores a sentinel that names none: `None`).
    pub final_room: Option<i32>,
    /// The party position when `in_area` names an area of the map.
    pub here: Option<WalkPosition>,
    /// Raid `in_battle`.
    pub in_battle: Option<bool>,
    /// Raid `goal_ids`.
    pub goal_ids: Option<Vec<String>>,
    /// Raid `quest_type` (for example `explore`).
    pub quest_type: Option<String>,
    /// Raid dungeon id (for example `warrens`).
    pub dungeon: Option<String>,
    pub torchlight: Option<f32>,
    pub issues: Vec<WalkIssue>,
}

impl WalkSnapshot {
    /// Joins the two views. Pure and total: any document gives a snapshot,
    /// with [`WalkIssue`]s for what could not be read.
    pub fn new(map: &MapView<'_>, raid: &RaidView<'_>) -> WalkSnapshot {
        let mut issues = Vec::new();
        let views = map.areas();
        // First pass: ids, so doors can be resolved against real areas.
        let mut ids: Vec<i32> = Vec::new();
        let mut kept: Vec<&AreaView<'_>> = Vec::new();
        for a in &views {
            match a.id() {
                None => issues.push(WalkIssue::AreaWithoutId),
                Some(id) if ids.contains(&id) => issues.push(WalkIssue::DuplicateAreaId),
                Some(id) => {
                    ids.push(id);
                    kept.push(a);
                }
            }
        }
        if kept.is_empty() {
            issues.push(WalkIssue::NoAreas);
        }
        let areas: Vec<WalkArea> = kept
            .iter()
            .map(|a| WalkArea {
                id: a.id().unwrap_or_default(),
                name: a.name().to_owned(),
                kind: a.kind().map(AreaKind::from_stored),
                knowledge: a.knowledge(),
                tiles: a
                    .tiles()
                    .iter()
                    .map(|t| WalkTile {
                        name: t.name().to_owned(),
                        knowledge: t.knowledge(),
                        content: t.content(),
                        trap: t.trap(),
                        curio_prop: t.curio_prop(),
                        map_pos: match t.map_position() {
                            Some(&[x, y]) if x.is_finite() && y.is_finite() => Some((x, y)),
                            _ => None,
                        },
                    })
                    .collect(),
                links: a
                    .doors()
                    .iter()
                    .filter_map(|d| {
                        let to = d.area_to?;
                        (ids.contains(&to)).then_some(WalkLink {
                            door: d.index,
                            to,
                            tile_to: d.tile_to,
                        })
                    })
                    .collect(),
            })
            .collect();
        let known = |id: Option<i32>| id.filter(|i| ids.contains(i));
        let here = match known(raid.in_area()) {
            Some(area) => Some(WalkPosition {
                area,
                tile: raid.area_tile(),
            }),
            None => {
                issues.push(WalkIssue::PositionUnknown);
                None
            }
        };
        WalkSnapshot {
            areas,
            entrance: known(map.entrance_id()),
            final_room: known(map.final_room_id()),
            here,
            in_battle: raid.in_battle(),
            goal_ids: raid.goal_ids().map(<[String]>::to_vec),
            quest_type: raid.quest_type().map(str::to_owned),
            dungeon: raid.dungeon().map(str::to_owned),
            torchlight: raid.torchlight(),
            issues,
        }
    }

    /// The area with this id.
    pub fn area(&self, id: i32) -> Option<&WalkArea> {
        self.areas.iter().find(|a| a.id == id)
    }

    /// Areas adjacent to `id`: the door targets of `id` plus every area with
    /// a door to `id` (the file stores a door on one side only: rooms point
    /// at hallways, hallways at nothing in the fixture). Sorted by id, no
    /// duplicates, never `id` itself.
    pub fn neighbors(&self, id: i32) -> Vec<i32> {
        let mut out: Vec<i32> = Vec::new();
        for a in &self.areas {
            if a.id == id {
                out.extend(a.links.iter().map(|l| l.to));
            } else if a.links.iter().any(|l| l.to == id) {
                out.push(a.id);
            }
        }
        out.retain(|&n| n != id);
        out.sort_unstable();
        out.dedup();
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dson::{Document, Node, Object, SaveFormat, Value};

    const SENTINEL: i32 = 1_701_736_302;

    fn obj(nodes: Vec<(&str, Value)>) -> Value {
        Value::Object(Object {
            nodes: nodes
                .into_iter()
                .map(|(n, v)| Node {
                    name: n.to_owned(),
                    value: v,
                })
                .collect(),
        })
    }

    fn doc(root: Vec<(&str, Value)>) -> Document {
        Document::new(
            0,
            SaveFormat::Dson,
            Node {
                name: "base_root".into(),
                value: obj(root),
            },
        )
    }

    /// One area of the static part: `(key, id, kind, doors as (index, to))`.
    type StaticArea<'a> = (&'a str, i32, i32, Vec<(u32, i32)>);

    fn static_area(a: &StaticArea<'_>) -> (String, Value) {
        let mut fields = vec![("id", Value::Int(a.1)), ("kind", Value::Int(a.2))];
        let door_names: Vec<String> = (0..8).map(|i| format!("door{i}")).collect();
        for (i, name) in door_names.iter().enumerate() {
            let to =
                a.3.iter()
                    .find(|(idx, _)| *idx as usize == i)
                    .map_or(SENTINEL, |d| d.1);
            fields.push((
                name.as_str(),
                obj(vec![
                    ("area_to", Value::Int(to)),
                    ("tile_to", Value::Int(0)),
                    ("implied", Value::Bool(true)),
                ]),
            ));
        }
        fields.push((
            "tiles",
            obj(vec![(
                "tile0",
                obj(vec![
                    ("type", Value::Int(3)),
                    ("mappos", Value::FloatVec(vec![1.0, 2.0])),
                ]),
            )]),
        ));
        (a.0.to_owned(), obj(fields))
    }

    fn dyn_area(knowledge: i32) -> Value {
        obj(vec![
            ("knowledge", Value::Int(knowledge)),
            (
                "tiles",
                obj(vec![(
                    "tile0",
                    obj(vec![
                        ("content", Value::Int(0)),
                        ("knowledge", Value::Int(knowledge)),
                        ("trap", Value::Int(0)),
                        ("curio_prop", Value::Int(0)),
                    ]),
                )]),
            ),
        ])
    }

    /// Map file: `rooA(1) -door0-> coAB(2) <-door0- rooB(3)`; `rooC(4)` has no
    /// door. Knowledge per area in the same order.
    fn map_doc(entrance: i32, final_room: i32, knowledge: [i32; 4]) -> Document {
        let statics: Vec<StaticArea<'_>> = vec![
            ("rooA", 1, 0, vec![(0, 2)]),
            ("coAB", 2, 1, vec![]),
            ("rooB", 3, 0, vec![(0, 2), (1, 99)]),
            ("rooC", 4, 0, vec![]),
        ];
        let static_areas = Object {
            nodes: statics
                .iter()
                .map(|a| {
                    let (n, v) = static_area(a);
                    Node { name: n, value: v }
                })
                .collect(),
        };
        let static_root = doc(vec![("areas", Value::Object(static_areas))]);
        let dynamic_areas = Object {
            nodes: ["rooA", "coAB", "rooB", "rooC"]
                .iter()
                .zip(knowledge)
                .map(|(n, k)| Node {
                    name: (*n).to_owned(),
                    value: dyn_area(k),
                })
                .collect(),
        };
        doc(vec![(
            "map",
            obj(vec![
                ("entrance_id", Value::Int(entrance)),
                ("final_room_id", Value::Int(final_room)),
                (
                    "static_dynamic",
                    obj(vec![
                        ("static_save", Value::Embedded(Box::new(static_root))),
                        ("areas", Value::Object(dynamic_areas)),
                    ]),
                ),
            ]),
        )])
    }

    fn raid_doc(in_area: i32, in_battle: bool) -> Document {
        doc(vec![
            ("in_area", Value::Int(in_area)),
            ("areatile", Value::Int(2)),
            ("torchlight", Value::Float(70.0)),
            ("inbattle", Value::Bool(in_battle)),
            (
                "raid_instance",
                obj(vec![
                    ("dungeon", Value::Str("warrens".into())),
                    ("type", Value::Str("explore".into())),
                    ("goal_ids", Value::StrVec(vec!["explore_all_rooms".into()])),
                ]),
            ),
        ])
    }

    fn snapshot(map: &Document, raid: &Document) -> WalkSnapshot {
        WalkSnapshot::new(&MapView::new(map).unwrap(), &RaidView::new(raid).unwrap())
    }

    #[test]
    fn joins_areas_links_and_position() {
        let s = snapshot(&map_doc(1, SENTINEL, [3, 1, 1, 0]), &raid_doc(2, false));
        assert_eq!(s.areas.len(), 4);
        assert!(s.issues.is_empty(), "{:?}", s.issues);
        let a = s.area(1).unwrap();
        assert_eq!(
            (a.name.as_str(), a.kind, a.knowledge),
            ("rooA", Some(AreaKind::Room), Some(3))
        );
        assert_eq!(s.area(2).unwrap().kind, Some(AreaKind::Hallway));
        assert_eq!(a.tiles[0].map_pos, Some((1.0, 2.0)));
        assert_eq!(s.entrance, Some(1));
        // The sentinel names no area: no final room.
        assert_eq!(s.final_room, None);
        assert_eq!(
            s.here,
            Some(WalkPosition {
                area: 2,
                tile: Some(2)
            })
        );
        // Door 1 of rooB points at id 99, which is not on the map: dropped.
        assert_eq!(
            s.area(3).unwrap().links,
            vec![WalkLink {
                door: 0,
                to: 2,
                tile_to: Some(0)
            }]
        );
    }

    #[test]
    fn neighbors_are_symmetric_sorted_and_exclude_unlinked() {
        let s = snapshot(&map_doc(1, 3, [3, 1, 1, 1]), &raid_doc(1, false));
        assert_eq!(s.final_room, Some(3));
        // rooA -> coAB, rooB -> coAB, so coAB sees both rooms.
        assert_eq!(s.neighbors(1), vec![2]);
        assert_eq!(s.neighbors(2), vec![1, 3]);
        assert_eq!(s.neighbors(3), vec![2]);
        assert_eq!(s.neighbors(4), Vec::<i32>::new());
        assert_eq!(s.neighbors(12345), Vec::<i32>::new());
    }

    #[test]
    fn unknown_position_and_battle_flag_are_reported_not_guessed() {
        let s = snapshot(&map_doc(1, SENTINEL, [3, 1, 1, 1]), &raid_doc(777, true));
        assert_eq!(s.here, None);
        assert!(s.issues.contains(&WalkIssue::PositionUnknown));
        assert_eq!(s.in_battle, Some(true));
        let none = snapshot(&map_doc(1, SENTINEL, [3, 1, 1, 1]), &doc(vec![]));
        assert_eq!(none.here, None);
        assert_eq!(none.in_battle, None);
        assert_eq!(none.goal_ids, None);
    }

    #[test]
    fn a_wrong_file_gives_no_areas_and_an_issue() {
        let s = snapshot(&doc(vec![]), &raid_doc(1, false));
        assert!(s.areas.is_empty());
        assert!(s.issues.contains(&WalkIssue::NoAreas));
        assert_eq!(s.entrance, None);
    }

    #[test]
    fn real_upstream_fixture_is_one_connected_graph_with_the_party_on_it() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/upstream/profile1");
        let map = Document::read(&dir.join("persist.map.json")).unwrap();
        let raid = Document::read(&dir.join("persist.raid.json")).unwrap();
        let s = snapshot(&map, &raid);
        assert_eq!(s.areas.len(), 18);
        assert!(s.issues.is_empty(), "{:?}", s.issues);
        assert!(s.here.is_some() && s.entrance.is_some());
        // Explore quest: the stored final room is the "none" sentinel.
        assert_eq!(s.final_room, None);
        assert_eq!(s.quest_type.as_deref(), Some("explore"));
        assert_eq!(
            s.goal_ids.as_deref(),
            Some(&["explore_all_rooms".to_owned()][..])
        );
        // Flood fill from the entrance reaches every area.
        let mut seen = vec![s.entrance.unwrap()];
        let mut i = 0;
        while i < seen.len() {
            for n in s.neighbors(seen[i]) {
                if !seen.contains(&n) {
                    seen.push(n);
                }
            }
            i += 1;
        }
        assert_eq!(seen.len(), s.areas.len());
        // Every hallway touches exactly two rooms (rooms hold the doors).
        for a in s.areas.iter().filter(|a| a.kind == Some(AreaKind::Hallway)) {
            let n = s.neighbors(a.id);
            assert_eq!(n.len(), 2, "{}", a.name);
            assert!(
                n.iter()
                    .all(|&r| s.area(r).unwrap().kind == Some(AreaKind::Room))
            );
        }
    }
}
