//! Message keys and Fluent catalogs. English (`locales/en/hud.ftl`) is the
//! source catalog compiled into the binary; other locales translate any
//! subset and fall back to English per key, then to the key itself.

use std::borrow::Cow;
use std::fmt;

use fluent_bundle::{FluentArgs, FluentBundle, FluentResource, FluentValue};
use unic_langid::LanguageIdentifier;

/// English source catalog.
pub const EN_FTL: &str = include_str!("../locales/en/hud.ftl");
/// Korean catalog (complete: every English key is translated).
pub const KO_FTL: &str = include_str!("../locales/ko/hud.ftl");

/// Locales with an embedded catalog, `(tag, source)`.
pub const LOCALES: &[(&str, &str)] = &[("en", EN_FTL), ("ko", KO_FTL)];

/// Environment variable that selects the catalog locale (a BCP-47 tag such
/// as `ko`, or `auto`); the `--locale` option wins over it.
pub const LOCALE_ENV: &str = "DD_ADVISOR_LOCALE";

/// Maps a Windows UI language id (LANGID, as `GetUserDefaultUILanguage`
/// returns it) to a catalog tag: the primary language is the low 10 bits.
/// `None` when we have no catalog for it.
pub fn locale_for_langid(langid: u16) -> Option<&'static str> {
    match langid & 0x03ff {
        0x12 => Some("ko"),
        0x09 => Some("en"),
        _ => None,
    }
}

/// The Windows UI language as a catalog tag; `None` off Windows or when it
/// has no catalog.
pub fn system_locale() -> Option<String> {
    #[cfg(any(windows, feature = "win32-typecheck"))]
    {
        crate::win32::system_ui_language_id()
            .and_then(locale_for_langid)
            .map(str::to_owned)
    }
    #[cfg(not(any(windows, feature = "win32-typecheck")))]
    {
        None
    }
}

/// Picks the locale tag. Order: an explicit tag (not `auto`/empty), then the
/// environment setting (not `auto`/empty), then the system UI language, then
/// English. The result is passed to [`Catalog::for_locale`], which maps an
/// unknown tag to English.
pub fn resolve_locale(explicit: &str, env: Option<&str>, system: Option<&str>) -> String {
    let set = |s: &str| {
        let s = s.trim();
        (!s.is_empty() && !s.eq_ignore_ascii_case("auto")).then(|| s.to_owned())
    };
    set(explicit)
        .or_else(|| env.and_then(set))
        .or_else(|| system.and_then(set))
        .unwrap_or_else(|| "en".to_owned())
}

/// [`resolve_locale`] with the real environment and Windows UI language.
pub fn auto_locale(explicit: &str) -> String {
    resolve_locale(
        explicit,
        std::env::var(LOCALE_ENV).ok().as_deref(),
        system_locale().as_deref(),
    )
}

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

    /// Whether this locale needs a Hangul-capable fallback font.
    pub fn needs_hangul(&self) -> bool {
        self.locale == "ko"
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

/// Names of the placeholders (`{ $name }`) used in a message source text,
/// sorted and deduplicated (for catalog consistency checks).
pub fn placeholders(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut rest = text;
    while let Some(i) = rest.find('$') {
        rest = &rest[i + 1..];
        let n: String = rest
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
            .collect();
        if !n.is_empty() {
            out.push(n);
        }
    }
    out.sort();
    out.dedup();
    out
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

    fn messages(src: &str) -> std::collections::BTreeMap<String, String> {
        src.lines()
            .filter(|l| l.starts_with(|c: char| c.is_ascii_alphabetic()))
            .filter_map(|l| l.split_once('='))
            .map(|(k, v)| (k.trim().to_owned(), v.trim().to_owned()))
            .collect()
    }

    /// CI check: every English key has a Korean key, and nothing else.
    #[test]
    fn korean_has_every_english_key_and_no_extra() {
        let en = keys(EN_FTL);
        let ko = keys(KO_FTL);
        let missing: Vec<_> = en.iter().filter(|k| !ko.contains(k)).collect();
        assert!(missing.is_empty(), "ko is missing keys: {missing:?}");
        let extra: Vec<_> = ko.iter().filter(|k| !en.contains(k)).collect();
        assert!(extra.is_empty(), "ko has keys not in en: {extra:?}");
        let mut dedup = ko.clone();
        dedup.sort();
        dedup.dedup();
        assert_eq!(dedup.len(), ko.len(), "duplicate ko keys");
    }

    /// No missing (or invented) placeholders: each ko message uses exactly
    /// the placeholders of its English message.
    #[test]
    fn korean_placeholders_match_english() {
        let en = messages(EN_FTL);
        let ko = messages(KO_FTL);
        for (k, e) in &en {
            let t = ko.get(k).unwrap_or_else(|| panic!("ko lacks {k}"));
            assert_eq!(placeholders(t), placeholders(e), "{k}: {t:?} vs {e:?}");
            assert!(!t.is_empty(), "{k} is empty in ko");
        }
    }

    /// Every ko message formats with the English message's arguments and
    /// without a Fluent error (so no key silently falls back to English).
    #[test]
    fn korean_formats_every_key_without_fallback() {
        let en = messages(EN_FTL);
        let ko = Catalog::for_locale("ko");
        for (k, e) in &en {
            let mut m = Message::new(k.clone());
            for p in placeholders(e) {
                let name: &'static str = Box::leak(p.into_boxed_str());
                m = m.arg(name, "7");
            }
            let s = ko.tr(&m);
            assert_ne!(&s, k, "{k} fell back to the key");
            assert!(!s.contains('$') && !s.contains('{'), "{k}: {s}");
            let (bundle, _) = bundle("ko", KO_FTL);
            assert!(bundle.has_message(k), "{k} not in ko bundle");
        }
    }

    #[test]
    fn korean_labels_read_as_win_rate() {
        let ko = Catalog::for_locale("ko");
        assert_eq!(ko.tr(&"headline-expedition".into()), "원정 승률");
        assert_eq!(ko.tr(&"hud-actions-hint-best".into()), "지금 누를 확률");
        assert!(ko.needs_hangul());
        assert!(!Catalog::english().needs_hangul());
    }

    #[test]
    fn locale_resolution_order() {
        // explicit > env > system > en
        assert_eq!(resolve_locale("ko", Some("en"), Some("en")), "ko");
        assert_eq!(resolve_locale("auto", Some("ko"), Some("en")), "ko");
        assert_eq!(resolve_locale("", None, Some("ko")), "ko");
        assert_eq!(resolve_locale("auto", Some("auto"), Some("ko")), "ko");
        assert_eq!(resolve_locale("auto", Some(" "), None), "en");
        assert_eq!(resolve_locale("en", Some("ko"), Some("ko")), "en");
        assert_eq!(locale_for_langid(0x0412), Some("ko")); // ko-KR
        assert_eq!(locale_for_langid(0x0409), Some("en")); // en-US
        assert_eq!(locale_for_langid(0x0411), None); // ja-JP: no catalog
    }

    #[test]
    fn fallback_chain_locale_then_english_then_key() {
        let ko = Catalog::for_locale("ko-KR");
        assert_eq!(ko.locale(), "ko");
        assert_eq!(ko.tr(&"headline-campaign".into()), "캠페인 승률");
        assert_eq!(ko.tr(&"action-pass".into()), "턴 넘기기");
        // Unknown everywhere: the key.
        assert_eq!(ko.tr(&"no-such-key".into()), "no-such-key");
        assert!(!ko.has("no-such-key"));
        assert_eq!(Catalog::for_locale("xx").locale(), "en");
    }

    /// D-068: no catalog value shown as a score or headline label says
    /// "fight" (en) or "전투" (ko); "combat-level value" is a source line.
    #[test]
    fn score_labels_never_say_fight() {
        for (src, bad) in [(EN_FTL, "fight"), (KO_FTL, "전투")] {
            for (k, v) in messages(src) {
                let label = k.starts_with("hud-")
                    || k.starts_with("headline-")
                    || k.starts_with("scope-")
                    || k.starts_with("setting-")
                    || k == "live-near-tie";
                if label {
                    assert!(!v.to_lowercase().contains(bad), "{k} = {v}");
                }
            }
        }
    }
}
