//! View over `persist.estate.json`: the town stockpile.

use crate::dson::{Document, Object};

use super::{ViewError, indexed_objects, root_of};

/// `persist.estate.json`.
#[derive(Clone, Copy, Debug)]
pub struct EstateView<'a> {
    root: &'a Object,
}

/// One currency in the wallet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WalletEntry<'a> {
    /// Currency id: `gold`, `bust`, `portrait`, `deed`, `crest`, `blueprint`.
    pub kind: Option<&'a str>,
    /// Amount held.
    pub amount: Option<i32>,
}

impl<'a> EstateView<'a> {
    /// Wrap a decoded `persist.estate.json`.
    pub fn new(doc: &'a Document) -> Result<Self, ViewError> {
        Ok(EstateView {
            root: root_of(doc)?,
        })
    }

    /// The whole root object, including fields this view does not model.
    pub fn raw(&self) -> &'a Object {
        self.root
    }

    /// `wallet`: gold and heirlooms.
    pub fn wallet(&self) -> Vec<WalletEntry<'a>> {
        let Some(wallet) = self.root.object("wallet") else {
            return Vec::new();
        };
        indexed_objects(wallet)
            .map(|(_, o)| WalletEntry {
                kind: o.str("type"),
                amount: o.i32("amount"),
            })
            .collect()
    }

    /// Amount of one currency (`None` if the wallet has no such entry).
    pub fn amount_of(&self, kind: &str) -> Option<i32> {
        self.wallet()
            .into_iter()
            .find(|e| e.kind == Some(kind))?
            .amount
    }

    /// Gold in the wallet.
    pub fn gold(&self) -> Option<i32> {
        self.amount_of("gold")
    }

    /// `trinkets.items`: ids of the unequipped trinkets in storage.
    pub fn trinket_ids(&self) -> Vec<&'a str> {
        let Some(items) = self.root.object("trinkets").and_then(|t| t.object("items")) else {
            return Vec::new();
        };
        indexed_objects(items)
            .filter_map(|(_, o)| o.str("id"))
            .collect()
    }

    /// `endless_wave_highscore`.
    pub fn endless_wave_highscore(&self) -> Option<i32> {
        self.root.i32("endless_wave_highscore")
    }
}
