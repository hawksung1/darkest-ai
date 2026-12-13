//! Cross-reference check over a loaded [`GameData`]: names and ids that one
//! table uses but no table defines. On a real install this finds both data
//! the parser failed to read and references the parser does not follow yet.

use std::collections::BTreeSet;

use crate::loader::GameData;

/// A reference that points at nothing.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct DanglingRef {
    /// What holds the reference, for example `hero crusader skill smash`.
    pub from: String,
    /// What kind of thing is missing: `effect`, `buff` or `brain`.
    pub kind: &'static str,
    /// The missing name or id.
    pub missing: String,
}

impl GameData {
    /// Lists references to effects, buffs and brains that are not defined.
    /// Sorted and deduplicated.
    pub fn dangling_references(&self) -> Vec<DanglingRef> {
        let mut out = BTreeSet::new();
        let mut effect = |from: String, name: &str| {
            if !self.effects.contains_key(name) {
                out.insert(DanglingRef {
                    from,
                    kind: "effect",
                    missing: name.to_owned(),
                });
            }
        };
        for h in self.heroes.values() {
            for s in &h.skills {
                let from = format!("hero {} skill {}", h.id, s.id);
                for e in &s.effects {
                    effect(from.clone(), e);
                }
                for (_, list) in &s.mode_effects {
                    for e in list {
                        effect(from.clone(), e);
                    }
                }
            }
            for r in &h.riposte_skills {
                for e in &r.effects {
                    effect(format!("hero {} riposte {}", h.id, r.id), e);
                }
            }
        }
        for m in self.monsters.values() {
            for s in &m.skills {
                for e in &s.effects {
                    effect(format!("monster {} skill {}", m.id, s.id), e);
                }
            }
        }
        let mut buff = |from: String, id: &str| {
            if !self.buffs.contains_key(id) {
                out.insert(DanglingRef {
                    from,
                    kind: "buff",
                    missing: id.to_owned(),
                });
            }
        };
        for e in self.effects.values() {
            for b in &e.buff_ids {
                buff(format!("effect {}", e.name), b);
            }
        }
        for q in self.quirks.values() {
            for b in &q.buffs {
                buff(format!("quirk {}", q.id), b);
            }
        }
        for t in self.traits.values() {
            for b in &t.buff_ids {
                buff(format!("trait {}", t.id), b);
            }
        }
        for t in self.trinkets.values() {
            for b in &t.buffs {
                buff(format!("trinket {}", t.id), b);
            }
        }
        for h in self.heroes.values() {
            if let Some(dd) = &h.deaths_door {
                let lists = [
                    &dd.buffs,
                    &dd.recovery_buffs,
                    &dd.recovery_heart_attack_buffs,
                ];
                for list in lists.into_iter().flatten() {
                    for b in list {
                        buff(format!("hero {} deaths_door", h.id), b);
                    }
                }
            }
        }
        for m in self.monsters.values() {
            if let Some(b) = &m.monster_brain
                && !self.brains.contains_key(b)
            {
                out.insert(DanglingRef {
                    from: format!("monster {}", m.id),
                    kind: "brain",
                    missing: b.clone(),
                });
            }
        }
        out.into_iter().collect()
    }
}
