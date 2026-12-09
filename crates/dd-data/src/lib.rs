//! Read-only parser for DD1 game data: `.darkest` files and JSON data in the
//! install folder, plus install path detection (Steam registry key ->
//! `libraryfolders.vdf` -> app 262060). Placeholder: Phase 1 work.
//!
//! Never writes to the install folder (CLAUDE.md rule 1).

/// Steam app ID of Darkest Dungeon 1.
pub const DD1_STEAM_APP_ID: u32 = 262_060;

#[cfg(test)]
mod tests {
    #[test]
    fn app_id_is_dd1() {
        assert_eq!(super::DD1_STEAM_APP_ID, 262_060);
    }
}
