//! Message keys and Fluent catalogs. English (`locales/en/hud.ftl`) is the
//! source catalog compiled into the binary; other locales translate any
//! subset and fall back to English per key, then to the key itself.

use std::borrow::Cow;
use std::fmt;

use fluent_bundle::{FluentArgs, FluentBundle, FluentResource, FluentValue};
use unic_langid::LanguageIdentifier;

/// English source catalog.
pub const EN_FTL: &str = include_str!("../locales/en/hud.ftl");
/// Korean catalog (stub).
pub const KO_FTL: &str = include_str!("../locales/ko/hud.ftl");

/// Locales with an embedded catalog, `(tag, source)`.
pub const LOCALES: &[(&str, &str)] = &[("en", EN_FTL), ("ko", KO_FTL)];

/// A user-visible text: a catalog key plus named arguments. Arguments are
/// already formatted strings (numbers are formatted by the caller), so
/// catalogs never see raw floats.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    pub key: Cow<'static, str>,
    pub args: Vec<(&'static str, String)>,
}

impl Message {
    pub fn new(key: impl Into<Cow<'static, str>>) -> Self {
        Message {
            key: key.into(),
            args: Vec::new(),
        }
    }

    /// Builder: add a named argument.
    pub fn arg(mut self, name: &'static str, value: impl fmt::Display) -> Self {
        self.args.push((name, value.to_string()));
        self
    }
}

impl From<&'static str> for Message {
    fn from(key: &'static str) -> Self {
        Message::new(key)
    }
}

type Bundle = FluentBundle<FluentResource>;

/// A locale catalog with the English fallback.
pub struct Catalog {
    locale: String,
    primary: Bundle,
    fallback: Option<Bundle>,
}

impl fmt::Debug for Catalog {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Catalog")
            .field("locale", &self.locale)
            .field("has_fallback", &self.fallback.is_some())
            .finish()
    }
}

/// Parses `src` into a bundle for `tag`. Returns the Fluent parse errors as
/// strings (the bundle keeps every entry that parsed).
pub fn bundle(tag: &str, src: &str) -> (Bundle, Vec<String>) {
    let lang: LanguageIdentifier = tag.parse().unwrap_or_default();
    let mut b = FluentBundle::new(vec![lang]);
    // No Unicode isolation marks: the HUD draws plain left-to-right text and
    // the marks would show up as missing glyphs.
    b.set_use_isolating(false);
    let mut errors = Vec::new();
    let res = match FluentResource::try_new(src.to_owned()) {
        Ok(r) => r,
        Err((r, errs)) => {
            errors.extend(errs.iter().map(|e| format!("{e:?}")));
            r
        }
    };
    if let Err(errs) = b.add_resource(res) {
        errors.extend(errs.iter().map(|e| format!("{e:?}")));
    }
    (b, errors)
}

impl Catalog {
    /// The English catalog.
    pub fn english() -> Self {
        Catalog {
            locale: "en".into(),
            primary: bundle("en", EN_FTL).0,
            fallback: None,
        }
    }

    /// The catalog for a BCP-47 tag (`"ko"`, `"ko-KR"`, ...). Unknown
    /// locales give English.
    pub fn for_locale(tag: &str) -> Self {
        let lang = tag.split(['-', '_']).next().unwrap_or("").to_lowercase();
        match LOCALES.iter().find(|(t, _)| *t == lang && *t != "en") {
            Some((t, src)) => Catalog {
                locale: (*t).to_owned(),
                primary: bundle(t, src).0,
                fallback: Some(bundle("en", EN_FTL).0),
            },
            None => Catalog::english(),
        }
    }

    /// The locale actually used (`"en"` when the requested one is unknown).
    pub fn locale(&self) -> &str {
        &self.locale
    }

    /// Whether `key` resolves in this catalog or its fallback.
    pub fn has(&self, key: &str) -> bool {
        self.primary.has_message(key) || self.fallback.as_ref().is_some_and(|b| b.has_message(key))
    }

    /// Formats `m`; falls back to English, then to the key itself.
    pub fn tr(&self, m: &Message) -> String {
        std::iter::once(&self.primary)
            .chain(self.fallback.as_ref())
            .find_map(|b| format(b, m))
            .unwrap_or_else(|| m.key.to_string())
    }
}

fn format(b: &Bundle, m: &Message) -> Option<String> {
    let msg = b.get_message(&m.key)?;
    let pattern = msg.value()?;
    let mut args = FluentArgs::new();
    for (k, v) in &m.args {
        args.set(*k, FluentValue::from(v.as_str()));
    }
    let mut errors = Vec::new();
    let s = b.format_pattern(pattern, Some(&args), &mut errors);
    errors.is_empty().then(|| s.into_owned())
}

/// Every message key in `src` (for catalog consistency checks): lines of
/// the form `key = ...` at column 0. Our catalogs use only single-line
/// messages; multi-line values are indented and skipped.
pub fn keys(src: &str) -> Vec<String> {
    src.lines()
        .filter(|l| l.starts_with(|c: char| c.is_ascii_alphabetic()))
        .filter_map(|l| l.split_once('=').map(|(k, _)| k.trim().to_owned()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_catalogs_parse_without_errors() {
        for (tag, src) in LOCALES {
            let (_, errs) = bundle(tag, src);
            assert!(errs.is_empty(), "{tag}: {errs:?}");
        }
    }

    #[test]
    fn other_locales_only_use_english_keys() {
        let en = keys(EN_FTL);
        for (tag, src) in LOCALES {
            for k in keys(src) {
                assert!(en.contains(&k), "{tag} has key {k} missing in en");
            }
        }
    }

    #[test]
    fn formats_args_without_isolation_marks() {
        let c = Catalog::english();
        let s = c.tr(&Message::new("action-move").arg("rank", 3));
        assert_eq!(s, "Move to rank 3");
        assert!(!s.contains('\u{2068}'));
    }

    #[test]
    fn fallback_chain_locale_then_english_then_key() {
        let ko = Catalog::for_locale("ko-KR");
        assert_eq!(ko.locale(), "ko");
        assert_eq!(ko.tr(&"scope-fight".into()), "전투");
        // Not translated in the stub: English.
        assert_eq!(ko.tr(&"action-pass".into()), "Pass turn");
        // Unknown everywhere: the key.
        assert_eq!(ko.tr(&"no-such-key".into()), "no-such-key");
        assert!(!ko.has("no-such-key"));
        assert_eq!(Catalog::for_locale("xx").locale(), "en");
    }
}
