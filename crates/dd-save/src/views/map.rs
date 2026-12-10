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

    /// `map.bounds`: `[min_x, max_x, min_y, max_y]` in map-grid units.
    pub fn bounds(&self) -> Option<&'a [f32]> {
        match self.map()?.get("bounds")? {
            Value::FloatVec(v) => Some(v),
            _ => None,
        }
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
