//! Read-only DSON save parser (Phase 1). Plan: vendor the decoder of
//! `ddsavelib` 0.1.1 (MIT OR Apache-2.0, robojumper) with notice, patched for
//! stable Rust and the fields it does not know; see
//! `docs/research/language-verification.md`. Saves are only ever read from a
//! copy in the tool's data folder (CLAUDE.md rule 1).

/// Prefix of every DD1 save file name (`persist.*.json`).
pub const SAVE_FILE_PREFIX: &str = "persist.";

/// Whether `file_name` looks like a DD1 save file (binary DSON despite `.json`).
pub fn is_save_file_name(file_name: &str) -> bool {
    file_name.starts_with(SAVE_FILE_PREFIX) && file_name.ends_with(".json")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_save_file_names() {
        assert!(is_save_file_name("persist.raid.json"));
        assert!(is_save_file_name("persist.roster.json"));
        assert!(!is_save_file_name("persist.raid.json.bak"));
        assert!(!is_save_file_name("steam_autocloud.vdf"));
    }
}
