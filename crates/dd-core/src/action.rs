//! Actions and ranked actions.

use std::collections::BTreeMap;

/// A parameter value of an action (skill ID, target rank, ...).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ParamValue {
    Int(i64),
    Str(String),
}

impl From<i64> for ParamValue {
    fn from(v: i64) -> Self {
        Self::Int(v)
    }
}

impl From<&str> for ParamValue {
    fn from(v: &str) -> Self {
        Self::Str(v.to_owned())
    }
}

/// One thing the player can do. Identity is `kind` + `params`; `label` is
/// display-only and is ignored when comparing actions.
#[derive(Debug, Clone)]
pub struct Action {
    /// e.g. "skill", "move", "item", "retreat".
    pub kind: String,
    pub params: BTreeMap<String, ParamValue>,
    /// Display label (a message key, not free text).
    pub label: String,
}

/// The identity of an action, used for legality checks.
pub type ActionKey<'a> = (&'a str, &'a BTreeMap<String, ParamValue>);

impl Action {
    pub fn new(kind: impl Into<String>) -> Self {
        Self {
            kind: kind.into(),
            params: BTreeMap::new(),
            label: String::new(),
        }
    }

    /// Builder: add a parameter.
    pub fn with(mut self, key: impl Into<String>, value: impl Into<ParamValue>) -> Self {
        self.params.insert(key.into(), value.into());
        self
    }

    /// Identity used by [`crate::enforce_legal`].
    pub fn key(&self) -> ActionKey<'_> {
        (&self.kind, &self.params)
    }
}

impl PartialEq for Action {
    fn eq(&self, other: &Self) -> bool {
        self.key() == other.key()
    }
}

impl Eq for Action {}

/// A Brain's proposal: an action with a score and a reason (message key).
#[derive(Debug, Clone, PartialEq)]
pub struct RankedAction {
    pub action: Action,
    pub score: f32,
    pub reason: String,
}

impl RankedAction {
    pub fn new(action: Action, score: f32) -> Self {
        Self {
            action,
            score,
            reason: String::new(),
        }
    }
}
