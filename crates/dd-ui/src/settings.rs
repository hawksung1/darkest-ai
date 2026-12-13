//! Minimal HUD settings file (`docs/design/hud-scoring.md` 8).
//!
//! Format: one `key = value` per line; blank lines and lines starting with
//! `#` are ignored; unknown keys are ignored (forward compatible). Only
//! `headline_scopes` (`both` | `expedition` | `campaign`) exists today. An
//! unknown value falls back to the default (`both`), a missing or
//! unreadable file gives the defaults: a bad settings file never stops the
//! HUD. The file's location and the F11 settings window are not decided
//! yet (design 12 item 5), so nothing looks for a file on its own: callers
//! pass a path explicitly (`--settings`).

use std::path::Path;

use crate::model::HeadlineScopes;

/// The settings the HUD reads from a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Settings {
    pub headline_scopes: HeadlineScopes,
}

impl Settings {
    /// Parses settings text (see the module docs).
    pub fn parse(text: &str) -> Settings {
        let mut out = Settings::default();
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            if key.trim() == "headline_scopes" {
                out.headline_scopes = HeadlineScopes::parse_or_default(value);
            }
        }
        out
    }

    /// Reads and parses `path`; an unreadable file gives the defaults.
    pub fn load(path: &Path) -> Settings {
        std::fs::read_to_string(path)
            .map(|t| Settings::parse(&t))
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_known_values_and_falls_back_to_both() {
        let p = |t: &str| Settings::parse(t).headline_scopes;
        assert_eq!(p(""), HeadlineScopes::Both);
        assert_eq!(
            p("headline_scopes = expedition"),
            HeadlineScopes::Expedition
        );
        assert_eq!(
            p("# c\n  headline_scopes=Campaign \n"),
            HeadlineScopes::Campaign
        );
        assert_eq!(p("headline_scopes = both"), HeadlineScopes::Both);
        assert_eq!(p("headline_scopes = none"), HeadlineScopes::Both);
        assert_eq!(p("headline_scopes ="), HeadlineScopes::Both);
        assert_eq!(p("other = 1\nnot a pair"), HeadlineScopes::Both);
    }

    #[test]
    fn a_missing_file_gives_the_defaults() {
        let s = Settings::load(Path::new("/nonexistent/dd-settings.txt"));
        assert_eq!(s, Settings::default());
    }
}
