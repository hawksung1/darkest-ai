//! View over `persist.map.json`: the dungeon map of the current run.
//!
//! The file exists only while the player is in a dungeon. It stores the layout
//! twice: a static part (an embedded file under `static_dynamic.static_save`
//! with rooms, doors and tiles) and a dynamic part (`static_dynamic.areas`,
//! what the party has seen and found). [`AreaView`] joins them by area name.
//!
//! Numbers such as `kind`, `knowledge`, `content` and `trap` are returned as
//! stored: their meanings are not documented yet and none is assigned.

use crate::dson::{Document, Object, Value};

use super::{ViewError, root_of};

/// `persist.map.json`.
#[derive(Clone, Copy, Debug)]
pub struct MapView<'a> {
    root: &'a Object,
}

impl<'a> MapView<'a> {
    /// Wrap a decoded `persist.map.json`.
    pub fn new(doc: &'a Document) -> Result<Self, ViewError> {
        Ok(MapView {
            root: root_of(doc)?,
        })
    }

    /// The whole root object, including fields this view does not model.
    pub fn raw(&self) -> &'a Object {
        self.root
    }

    /// `map.bounds` **exactly as decoded**: `[min_x, max_x, min_y, max_y]` in
    /// map-grid units when the game wrote real bounds.
    ///
    /// Do not use these numbers without checking them: the tutorial map of build
    /// 28385 stores 16 bytes of ASCII text here (the decoder reads them
    /// faithfully as four meaningless floats such as `6.8e-33`; the bytes look
    /// like leftover memory, not a different format). Use
    /// [`MapView::grid_bounds`] for validated bounds, or
    /// [`MapView::tile_extent`] for the extent computed from the tiles.
    pub fn bounds(&self) -> Option<&'a [f32]> {
        match self.map()?.get("bounds")? {
            Value::FloatVec(v) => Some(v),
            _ => None,
        }
    }

    /// How to read the stored `map.bounds`; see [`BoundsReading`].
    pub fn bounds_reading(&self) -> BoundsReading {
        match self.bounds() {
            None => BoundsReading::Missing,
            Some(v) => match GridBounds::from_floats(v) {
                Some(b) => BoundsReading::Valid(b),
                None => BoundsReading::Implausible,
            },
        }
    }

    /// The stored `map.bounds` if they are plausible grid bounds (four finite
    /// whole numbers, `min <= max`, each at most 512 in magnitude), else `None`.
    /// Real maps store whole numbers such as `[-9, 9, -6, 7]` [confirmed on the
    /// one upstream fixture]; garbage like the tutorial's fails the check
    /// instead of being returned.
    pub fn grid_bounds(&self) -> Option<GridBounds> {
        match self.bounds_reading() {
            BoundsReading::Valid(b) => Some(b),
            _ => None,
        }
    }

    /// The extent of all static tile positions (`mappos`) over all areas, as
    /// bounds. In the one fixture with valid stored bounds this equals them
    /// exactly (`[-9, 9, -6, 7]`), so it is a derived substitute when the stored
    /// bounds are [`BoundsReading::Implausible`]; it is **derived, not stored**.
    /// `None` when no tile has a plausible position.
    pub fn tile_extent(&self) -> Option<GridBounds> {
        let mut extent: Option<[f32; 4]> = None;
        for area in self.areas() {
            for tile in area.tiles() {
                let Some(&[x, y]) = tile.map_position() else {
                    continue;
                };
                if !x.is_finite() || !y.is_finite() {
                    continue;
                }
                extent = Some(match extent {
                    None => [x, x, y, y],
                    Some([min_x, max_x, min_y, max_y]) => {
                        [min_x.min(x), max_x.max(x), min_y.min(y), max_y.max(y)]
                    }
                });
            }
        }
        GridBounds::from_floats(&extent?)
    }

    /// `map.populated`.
    pub fn populated(&self) -> Option<bool> {
        self.map()?.bool("populated")
    }

    /// `map.entrance_id`: id of the entrance area (matches [`AreaView::id`]).
    pub fn entrance_id(&self) -> Option<i32> {
        self.map()?.i32("entrance_id")
    }

    /// `map.final_room_id`: id of the last room (matches [`AreaView::id`]).
    pub fn final_room_id(&self) -> Option<i32> {
        self.map()?.i32("final_room_id")
    }

    /// All areas (rooms and hallways), static order first.
    pub fn areas(&self) -> Vec<AreaView<'a>> {
        let static_areas = self.static_root().and_then(|r| r.object("areas"));
        let dynamic_areas = self
            .map()
            .and_then(|m| m.object("static_dynamic"))
            .and_then(|s| s.object("areas"));
        let mut out: Vec<AreaView<'a>> = Vec::new();
        if let Some(areas) = static_areas {
            for node in areas.nodes() {
                if let Some(raw) = node.value.as_object() {
                    out.push(AreaView {
                        name: &node.name,
                        static_part: Some(raw),
                        dynamic_part: dynamic_areas.and_then(|d| d.object(&node.name)),
                    });
                }
            }
        }
        if let Some(areas) = dynamic_areas {
            for node in areas.nodes() {
                if let Some(raw) = node.value.as_object()
                    && !out.iter().any(|a| a.name == node.name)
                {
                    out.push(AreaView {
                        name: &node.name,
                        static_part: None,
                        dynamic_part: Some(raw),
                    });
                }
            }
        }
        out
    }

    /// The area whose id is `id` (for example [`RaidView::in_area`](super::RaidView::in_area)).
    pub fn area_by_id(&self, id: i32) -> Option<AreaView<'a>> {
        self.areas().into_iter().find(|a| a.id() == Some(id))
    }

    fn map(&self) -> Option<&'a Object> {
        self.root.object("map")
    }

    fn static_root(&self) -> Option<&'a Object> {
        self.map()?
            .object("static_dynamic")?
            .get("static_save")?
            .as_embedded()?
            .root_object()
    }
}

/// Bounds of the map on the grid, in map-grid units (tile `mappos` units).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GridBounds {
    /// Smallest x.
    pub min_x: i32,
    /// Largest x.
    pub max_x: i32,
    /// Smallest y.
    pub min_y: i32,
    /// Largest y.
    pub max_y: i32,
}

/// Largest coordinate magnitude accepted as plausible (real maps span about 20).
const MAX_GRID_COORD: f32 = 512.0;

impl GridBounds {
    /// Interpret `[min_x, max_x, min_y, max_y]`; `None` unless every value is a
    /// finite whole number within range and each min is at most its max.
    fn from_floats(v: &[f32]) -> Option<GridBounds> {
        let &[min_x, max_x, min_y, max_y] = v else {
            return None;
        };
        let whole = |x: f32| {
            (x.is_finite() && x.fract() == 0.0 && x.abs() <= MAX_GRID_COORD).then_some(x as i32)
        };
        let b = GridBounds {
            min_x: whole(min_x)?,
            max_x: whole(max_x)?,
            min_y: whole(min_y)?,
            max_y: whole(max_y)?,
        };
        (b.min_x <= b.max_x && b.min_y <= b.max_y).then_some(b)
    }

    /// Width in tiles (`max_x - min_x + 1`).
    pub fn width(&self) -> i32 {
        self.max_x - self.min_x + 1
    }

    /// Height in tiles (`max_y - min_y + 1`).
    pub fn height(&self) -> i32 {
        self.max_y - self.min_y + 1
    }
}

/// What the stored `map.bounds` field holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoundsReading {
    /// Plausible bounds.
    Valid(GridBounds),
    /// Present but not plausible grid bounds (the tutorial map of build 28385):
    /// the values are not to be used or printed.
    Implausible,
    /// No `map.bounds` float array.
    Missing,
}

/// A room or hallway.
#[derive(Clone, Copy, Debug)]
pub struct AreaView<'a> {
    name: &'a str,
    static_part: Option<&'a Object>,
    dynamic_part: Option<&'a Object>,
}

impl<'a> AreaView<'a> {
    /// The area's key in the file (a short code such as `rooB` or `coBC`).
    pub fn name(&self) -> &'a str {
        self.name
    }

    /// Static `id`: the number that `in_area`, `entrance_id` and door targets use.
    pub fn id(&self) -> Option<i32> {
        self.static_part?.i32("id")
    }

    /// Static `kind` as stored (0 for rooms and 1 for hallways in the fixtures;
    /// other values are not documented).
    pub fn kind(&self) -> Option<i32> {
        self.static_part?.i32("kind")
    }

    /// Static `bounds`.
    pub fn bounds(&self) -> Option<&'a [f32]> {
        match self.static_part?.get("bounds")? {
            Value::FloatVec(v) => Some(v),
            _ => None,
        }
    }

    /// Dynamic `knowledge` as stored (how much of the area the party knows;
    /// values 1 and 3 appear, meanings undocumented).
    pub fn knowledge(&self) -> Option<i32> {
        self.dynamic_part?.i32("knowledge")
    }

    /// Dynamic `reversed`.
    pub fn reversed(&self) -> Option<bool> {
        self.dynamic_part?.bool("reversed")
    }

    /// Static doors `door0`, `door1`, ... (unused doors point at the sentinel
    /// target stored by the game).
    pub fn doors(&self) -> Vec<DoorView> {
        let Some(part) = self.static_part else {
            return Vec::new();
        };
        part.nodes()
            .iter()
            .filter_map(|n| {
                let index: u32 = n.name.strip_prefix("door")?.parse().ok()?;
                let o = n.value.as_object()?;
                Some(DoorView {
                    index,
                    area_to: o.i32("area_to"),
                    tile_to: o.i32("tile_to"),
                    implied: o.bool("implied"),
                })
            })
            .collect()
    }

    /// Tiles (`tile0`, `tile1`, ...), joining static and dynamic data.
    pub fn tiles(&self) -> Vec<TileView<'a>> {
        let static_tiles = self.static_part.and_then(|p| p.object("tiles"));
        let dynamic_tiles = self.dynamic_part.and_then(|p| p.object("tiles"));
        let mut names: Vec<&'a str> = Vec::new();
        for tiles in [static_tiles, dynamic_tiles].into_iter().flatten() {
            for n in tiles.nodes() {
                if !names.contains(&n.name.as_str()) {
                    names.push(&n.name);
                }
            }
        }
        names
            .into_iter()
            .map(|name| TileView {
                name,
                static_part: static_tiles.and_then(|t| t.object(name)),
                dynamic_part: dynamic_tiles.and_then(|t| t.object(name)),
            })
            .collect()
    }
}

/// A door of an area.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DoorView {
    /// The number in the door's key (`door3` is 3).
    pub index: u32,
    /// Target area id.
    pub area_to: Option<i32>,
    /// Target tile index.
    pub tile_to: Option<i32>,
    /// `implied`.
    pub implied: Option<bool>,
}

/// A tile of an area.
#[derive(Clone, Copy, Debug)]
pub struct TileView<'a> {
    name: &'a str,
    static_part: Option<&'a Object>,
    dynamic_part: Option<&'a Object>,
}

impl<'a> TileView<'a> {
    /// The tile key (`tile0`, ...).
    pub fn name(&self) -> &'a str {
        self.name
    }

    /// Dynamic `content`: what the tile holds, as stored (undocumented codes).
    pub fn content(&self) -> Option<i32> {
        self.dynamic_part?.i32("content")
    }

    /// Dynamic `knowledge`, as stored.
    pub fn knowledge(&self) -> Option<i32> {
        self.dynamic_part?.i32("knowledge")
    }

    /// Dynamic `light`, as stored.
    pub fn light(&self) -> Option<i32> {
        self.dynamic_part?.i32("light")
    }

    /// Dynamic `trap`, as stored.
    pub fn trap(&self) -> Option<i32> {
        self.dynamic_part?.i32("trap")
    }

    /// Dynamic `curio_prop`: a name hash, 0 when none.
    pub fn curio_prop(&self) -> Option<i32> {
        self.dynamic_part?.i32("curio_prop")
    }

    /// The curio on the tile: [`TileView::curio_prop`] resolved to a curio id
    /// through `names`. `None` when the tile has no curio (hash 0), the field
    /// is unreadable, or the hash is not in `names` (an unknown hash stays a
    /// number, [`TileView::curio_prop`]). The bundled [`crate::NameTable::builtin`]
    /// resolves `crate`, `sack`, `sconce`, `stack_of_books`, `pile_of_bones` and
    /// `occult_scrawlings` in the fixture map (confirmed); extend it with the
    /// ids loaded from the install (`dd_data::econ`) for the rest.
    ///
    /// Whether a nonzero `curio_prop` means "curio still unopened" is
    /// **unverified**: in the one fixture map 4 tiles have a curio hash with
    /// `content` 0 and 5 have it with `content` 7.
    pub fn curio_id<'n>(&self, names: &'n crate::NameTable) -> Option<&'n str> {
        match self.curio_prop()? {
            0 => None,
            h => names.resolve(h),
        }
    }

    /// The trap on the tile: [`TileView::trap`] resolved to a trap id through
    /// `names` (`None` for hash 0, an unreadable field or an unknown hash).
    /// The one fixture hash is **not** in the bundled table, so trap ids need
    /// the install's trap table (`dd_data::econ`, which feeds `names`).
    pub fn trap_id<'n>(&self, names: &'n crate::NameTable) -> Option<&'n str> {
        match self.trap()? {
            0 => None,
            h => names.resolve(h),
        }
    }

    /// Static `obstacle` as stored (0 in all 54 tiles of the one fixture, so
    /// whether it is an obstacle-id hash or a flag is **unverified**).
    pub fn obstacle(&self) -> Option<i32> {
        self.static_part?.i32("obstacle")
    }

    /// Dynamic `mash_index` (-1 when none).
    pub fn mash_index(&self) -> Option<i32> {
        self.dynamic_part?.i32("mash_index")
    }

    /// Static `type`, as stored.
    pub fn tile_type(&self) -> Option<i32> {
        self.static_part?.i32("type")
    }

    /// Static `mappos`: `[x, y]` on the map grid.
    pub fn map_position(&self) -> Option<&'a [f32]> {
        match self.static_part?.get("mappos")? {
            Value::FloatVec(v) => Some(v),
            _ => None,
        }
    }
}
