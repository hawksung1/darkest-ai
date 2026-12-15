//! View over `persist.roster.json`: every hero, each stored as an embedded
//! DSON file (`heroes.<guid>.hero_file_data.raw_data`).
//!
//! In a dungeon the game keeps the current hit points and stress of the party
//! here, keyed by the same guid as `party.heroes` in `persist.raid.json`.

use crate::dson::{Document, Object};

use super::raid::{BuffView, RaidView, buffs_of};
use super::{ViewError, indexed_objects, root_of};

/// `persist.roster.json`.
#[derive(Clone, Copy, Debug)]
pub struct RosterView<'a> {
    root: &'a Object,
}

impl<'a> RosterView<'a> {
    /// Wrap a decoded `persist.roster.json`.
    pub fn new(doc: &'a Document) -> Result<Self, ViewError> {
        Ok(RosterView {
            root: root_of(doc)?,
        })
    }

    /// The whole root object, including fields this view does not model.
    pub fn raw(&self) -> &'a Object {
        self.root
    }

    /// `nextGuid`: the next guid the game will hand out.
    pub fn next_guid(&self) -> Option<i32> {
        self.root.i32("nextGuid")
    }

    /// `dismissed_hero_count`.
    pub fn dismissed_hero_count(&self) -> Option<i32> {
        self.root.i32("dismissed_hero_count")
    }

    /// `last_party.last_party_guids`: the previous party, as stored.
    pub fn last_party_guids(&self) -> Option<&'a [i32]> {
        self.root
            .object("last_party")?
            .get("last_party_guids")?
            .as_int_vec()
    }

    /// All heroes in file order. A hero whose embedded file is missing is still
    /// listed (its accessors return `None`), so nobody silently disappears.
    pub fn heroes(&self) -> Vec<HeroView<'a>> {
        let Some(heroes) = self.root.object("heroes") else {
            return Vec::new();
        };
        indexed_objects(heroes)
            .map(|(guid, entry)| HeroView {
                guid,
                root: entry
                    .object("hero_file_data")
                    .and_then(|d| d.get("raw_data"))
                    .and_then(|v| v.as_embedded())
                    .and_then(Document::root_object),
            })
            .collect()
    }

    /// The hero with this roster guid.
    pub fn hero(&self, guid: i32) -> Option<HeroView<'a>> {
        let guid = u64::try_from(guid).ok()?;
        self.heroes().into_iter().find(|h| h.guid == guid)
    }
}

/// One hero of the roster.
#[derive(Clone, Copy, Debug)]
pub struct HeroView<'a> {
    guid: u64,
    root: Option<&'a Object>,
}

impl<'a> HeroView<'a> {
    /// A hero view over an inline hero object (a Stage Coach recruit in
    /// `persist.town`, which has the same fields as an embedded roster hero).
    pub(crate) fn from_object(guid: u64, root: &'a Object) -> Self {
        HeroView {
            guid,
            root: Some(root),
        }
    }

    /// Roster guid (the key in `heroes`).
    pub fn guid(&self) -> u64 {
        self.guid
    }

    /// The hero's own object (the embedded file's root), if it decoded.
    pub fn raw(&self) -> Option<&'a Object> {
        self.root
    }

    /// `heroClass`: the class id (`crusader`, `vestal`, ...).
    pub fn class_id(&self) -> Option<&'a str> {
        self.root?.str("heroClass")
    }

    /// `actor.current_hp`: **absolute** hit points. The maximum is not stored;
    /// it follows from class, resolve level, armour rank and quirks.
    pub fn current_hp(&self) -> Option<f32> {
        self.actor()?.f32("current_hp")
    }

    /// `m_Stress`: stress as stored (a float, like `current_hp`).
    pub fn stress(&self) -> Option<f32> {
        self.root?.f32("m_Stress")
    }

    /// `resolveXp`: resolve experience points (the level follows from the game's
    /// level table; not computed here).
    pub fn resolve_xp(&self) -> Option<i32> {
        self.root?.i32("resolveXp")
    }

    /// `weapon_rank`.
    pub fn weapon_rank(&self) -> Option<i32> {
        self.root?.i32("weapon_rank")
    }

    /// `armour_rank`.
    pub fn armour_rank(&self) -> Option<i32> {
        self.root?.i32("armour_rank")
    }

    /// `roster.status`: the stored status number. Values 0, 1 and 3 have been
    /// seen; their meanings are **not documented**, so none is assigned.
    pub fn status(&self) -> Option<i32> {
        self.root?.i32("roster.status")
    }

    /// `affliction_type_id`: empty when none.
    pub fn affliction_type_id(&self) -> Option<&'a str> {
        self.root?.str("affliction_type_id")
    }

    /// `affliction_severity`.
    pub fn affliction_severity(&self) -> Option<i32> {
        self.root?.i32("affliction_severity")
    }

    /// `virtue_type_id`: empty when none.
    pub fn virtue_type_id(&self) -> Option<&'a str> {
        self.root?.str("virtue_type_id")
    }

    /// `steps_taken`.
    pub fn steps_taken(&self) -> Option<i32> {
        self.root?.i32("steps_taken")
    }

    /// `enemies_killed`.
    pub fn enemies_killed(&self) -> Option<i32> {
        self.root?.i32("enemies_killed")
    }

    /// `actor.stunned`: stun counter as stored.
    pub fn stunned(&self) -> Option<i32> {
        self.actor()?.i32("stunned")
    }

    /// `actor.performing_turn`: as stored (meaning unverified).
    pub fn performing_turn(&self) -> Option<i32> {
        self.actor()?.i32("performing_turn")
    }

    /// `actor.buff_group`: active buffs and debuffs.
    ///
    /// An empty list is ambiguous (no buff, or no readable group): use
    /// [`HeroView::has_buff_group`] to tell them apart.
    pub fn buffs(&self) -> Vec<BuffView<'a>> {
        buffs_of(self.actor())
    }

    /// Whether the hero's `actor.buff_group` block exists in the save (an
    /// empty block is present; a missing hero, actor or block is not). Only
    /// then is an empty [`HeroView::buffs`] "no buffs" rather than
    /// "unreadable" (CLAUDE.md rule 3).
    pub fn has_buff_group(&self) -> bool {
        self.actor().and_then(|a| a.object("buff_group")).is_some()
    }

    /// `quirks`: positive and negative quirks, keyed by quirk id.
    pub fn quirks(&self) -> Vec<QuirkView<'a>> {
        let Some(quirks) = self.root.and_then(|r| r.object("quirks")) else {
            return Vec::new();
        };
        quirks
            .nodes()
            .iter()
            .filter_map(|n| {
                Some(QuirkView {
                    id: &n.name,
                    raw: n.value.as_object()?,
                })
            })
            .collect()
    }

    /// `trinkets.items[].id`: ids of the equipped trinkets, in stored order.
    pub fn trinket_ids(&self) -> Vec<&'a str> {
        let Some(items) = self
            .root
            .and_then(|r| r.object("trinkets"))
            .and_then(|t| t.object("items"))
        else {
            return Vec::new();
        };
        items
            .nodes()
            .iter()
            .filter_map(|n| n.value.as_object()?.str("id"))
            .filter(|id| !id.is_empty())
            .collect()
    }

    /// `skills.selected_combat_skills`: skill ids the hero has equipped, with
    /// the stored number (the upgrade level of the skill).
    pub fn combat_skills(&self) -> Vec<(&'a str, Option<i32>)> {
        self.skill_list("selected_combat_skills")
    }

    /// `skills.selected_camping_skills`.
    pub fn camping_skills(&self) -> Vec<(&'a str, Option<i32>)> {
        self.skill_list("selected_camping_skills")
    }

    /// The hero's chosen name. **Player-chosen text**: never log or print it in
    /// shared output (the redacted dump does not).
    pub fn player_name(&self) -> Option<&'a str> {
        self.actor()?.str("name")
    }

    fn skill_list(&self, key: &str) -> Vec<(&'a str, Option<i32>)> {
        let Some(list) = self
            .root
            .and_then(|r| r.object("skills"))
            .and_then(|s| s.object(key))
        else {
            return Vec::new();
        };
        list.nodes()
            .iter()
            .map(|n| (n.name.as_str(), n.value.as_i32()))
            .collect()
    }

    fn actor(&self) -> Option<&'a Object> {
        self.root?.object("actor")
    }
}

/// One quirk of a hero.
#[derive(Clone, Copy, Debug)]
pub struct QuirkView<'a> {
    id: &'a str,
    raw: &'a Object,
}

impl<'a> QuirkView<'a> {
    /// Quirk id (`paranormania`, ...).
    pub fn id(&self) -> &'a str {
        self.id
    }

    /// `is_locked`: the player locked it in town.
    pub fn is_locked(&self) -> Option<bool> {
        self.raw.bool("is_locked")
    }

    /// `is_new`.
    pub fn is_new(&self) -> Option<bool> {
        self.raw.bool("is_new")
    }

    /// `mission_count`: as stored. Some real saves hold values that look like
    /// hashes or packed counters here, so treat large values as unreadable.
    pub fn mission_count(&self) -> Option<i32> {
        self.raw.i32("mission_count")
    }
}

/// A member of the dungeon party, joined across `persist.raid` and
/// `persist.roster`.
#[derive(Clone, Copy, Debug)]
pub struct PartyMember<'a> {
    /// Position in `party.heroes` as stored (0 first). Whether that is front
    /// rank first is taken from Orak's notes and not yet verified here.
    pub index: usize,
    /// Roster guid from `party.heroes`.
    pub guid: i32,
    /// The roster entry, `None` if the roster has no such hero.
    pub hero: Option<HeroView<'a>>,
}

/// The party of a raid joined with the roster, so hit points and stress can be
/// read for each member. A guid the roster lacks yields `hero: None`; nothing
/// is invented.
pub fn party_heroes<'a>(raid: &RaidView<'a>, roster: &RosterView<'a>) -> Vec<PartyMember<'a>> {
    raid.party_roster_guids()
        .unwrap_or_default()
        .iter()
        .enumerate()
        .map(|(index, &guid)| PartyMember {
            index,
            guid,
            hero: roster.hero(guid),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dson::{Node, Value};

    fn obj(nodes: Vec<(&str, Value)>) -> Object {
        Object {
            nodes: nodes
                .into_iter()
                .map(|(name, value)| Node {
                    name: name.to_owned(),
                    value,
                })
                .collect(),
        }
    }

    /// Synthetic hero objects: a present-but-empty `buff_group` is "no
    /// buffs", a missing one (or a missing actor / hero) is unreadable.
    #[test]
    fn has_buff_group_tells_an_empty_group_from_a_missing_one() {
        let with_empty = obj(vec![(
            "actor",
            Value::Object(obj(vec![("buff_group", Value::Object(Object::default()))])),
        )]);
        let without = obj(vec![(
            "actor",
            Value::Object(obj(vec![("current_hp", Value::Float(5.0))])),
        )]);
        let no_actor = obj(vec![("heroClass", Value::Str("syn".into()))]);
        fn hero(root: Option<&Object>) -> HeroView<'_> {
            HeroView { guid: 1, root }
        }
        assert!(hero(Some(&with_empty)).has_buff_group());
        assert!(hero(Some(&with_empty)).buffs().is_empty());
        assert!(!hero(Some(&without)).has_buff_group());
        assert!(!hero(Some(&no_actor)).has_buff_group());
        assert!(!hero(None).has_buff_group());
    }
}
