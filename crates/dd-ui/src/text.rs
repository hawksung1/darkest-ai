//! Fonts: the embedded Inter (OFL-1.1, see `assets/fonts/PROVENANCE.md`)
//! plus optional fallback fonts loaded at run time (e.g. a Hangul font),
//! with measuring and ellipsizing for the layout.

use std::fmt;

use fontdue::{Font, FontSettings};

/// Inter Regular 4.0 (OFL-1.1).
pub const INTER_REGULAR: &[u8] = include_bytes!("../assets/fonts/Inter-Regular.otf");
/// Inter SemiBold 4.0 (OFL-1.1).
pub const INTER_SEMIBOLD: &[u8] = include_bytes!("../assets/fonts/Inter-SemiBold.otf");
/// License text that must travel with the fonts.
pub const FONT_LICENSE: &str = include_str!("../assets/fonts/OFL.txt");

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Weight {
    Regular,
    SemiBold,
}

/// The primary fonts and fallbacks, by index: 0 = regular, 1 = semibold,
/// 2.. = fallbacks in the order added.
#[derive(Clone)]
pub struct FontSet {
    fonts: Vec<Font>,
}

impl fmt::Debug for FontSet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FontSet")
            .field("fonts", &self.fonts.len())
            .finish()
    }
}

/// A glyph placed by [`FontSet::layout`]: font index, glyph index, pen x.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlacedGlyph {
    pub font: usize,
    pub glyph: u16,
    pub x: f32,
}

const ELLIPSIS: char = '…';

impl FontSet {
    /// The embedded Inter Regular + SemiBold.
    pub fn embedded() -> Self {
        let load = |b: &'static [u8]| {
            Font::from_bytes(b, FontSettings::default()).expect("embedded font parses")
        };
        FontSet {
            fonts: vec![load(INTER_REGULAR), load(INTER_SEMIBOLD)],
        }
    }

    /// The fonts for `cat`: the embedded Inter, plus a Hangul fallback from
    /// `load_hangul` when the catalog needs one. A missing or unparsable
    /// font is not an error (Hangul then shows as missing-glyph boxes);
    /// the returned flag says whether the fallback was added.
    pub fn for_catalog_with(
        cat: &crate::i18n::Catalog,
        load_hangul: impl FnOnce() -> Option<Vec<u8>>,
    ) -> (Self, bool) {
        let mut fonts = FontSet::embedded();
        let added = cat.needs_hangul()
            && load_hangul().is_some_and(|bytes| fonts.add_fallback(bytes).is_ok());
        (fonts, added)
    }

    /// [`FontSet::for_catalog_with`] using the system Malgun Gothic
    /// (`%WINDIR%\Fonts\malgun.ttf`, read at run time, never shipped).
    /// Off Windows there is no system loader: Inter only.
    pub fn for_catalog(cat: &crate::i18n::Catalog) -> (Self, bool) {
        #[cfg(any(windows, feature = "win32-typecheck"))]
        let load = crate::win32::system_hangul_font;
        #[cfg(not(any(windows, feature = "win32-typecheck")))]
        let load = || None;
        Self::for_catalog_with(cat, load)
    }

    /// Adds a fallback font used for characters the primary fonts lack.
    pub fn add_fallback(&mut self, bytes: Vec<u8>) -> Result<(), String> {
        let f = Font::from_bytes(bytes, FontSettings::default()).map_err(str::to_owned)?;
        self.fonts.push(f);
        Ok(())
    }

    pub fn font(&self, i: usize) -> &Font {
        &self.fonts[i]
    }

    /// The font to draw `ch` with: the weight's primary font if it has the
    /// glyph, else the first fallback that has it, else the primary (which
    /// then draws its missing-glyph box).
    pub fn pick(&self, ch: char, weight: Weight) -> usize {
        let primary = match weight {
            Weight::Regular => 0,
            Weight::SemiBold => 1,
        };
        if self.fonts[primary].lookup_glyph_index(ch) != 0 {
            return primary;
        }
        (2..self.fonts.len())
            .find(|&i| self.fonts[i].lookup_glyph_index(ch) != 0)
            .unwrap_or(primary)
    }

    /// Ascent and descent (descent negative) of the primary font at `px`.
    pub fn line_metrics(&self, px: f32, weight: Weight) -> (f32, f32) {
        let i = usize::from(weight == Weight::SemiBold);
        self.fonts[i]
            .horizontal_line_metrics(px)
            .map(|m| (m.ascent, m.descent))
            .unwrap_or((px * 0.8, -px * 0.2))
    }

    /// Glyph positions along the baseline (x relative to the text start)
    /// and the total advance. Pen positions are rounded to whole pixels so
    /// glyph bitmaps are reused and output is stable.
    pub fn layout(&self, text: &str, px: f32, weight: Weight) -> (Vec<PlacedGlyph>, f32) {
        let mut out = Vec::with_capacity(text.len());
        let mut pen = 0.0f32;
        let mut prev: Option<(usize, char)> = None;
        for ch in text.chars() {
            let fi = self.pick(ch, weight);
            let font = &self.fonts[fi];
            if let Some((pf, pc)) = prev
                && pf == fi
            {
                pen += font.horizontal_kern(pc, ch, px).unwrap_or(0.0);
            }
            out.push(PlacedGlyph {
                font: fi,
                glyph: font.lookup_glyph_index(ch),
                x: pen.round(),
            });
            pen += font.metrics(ch, px).advance_width;
            prev = Some((fi, ch));
        }
        (out, pen)
    }

    /// Advance width of `text`.
    pub fn measure(&self, text: &str, px: f32, weight: Weight) -> f32 {
        self.layout(text, px, weight).1
    }

    /// `text`, cut and ended with "…" so it fits in `max_w`. Returns an
    /// empty string if not even the ellipsis fits.
    ///
    /// Linear in the text length: one layout pass gives the pen position
    /// of every character, the cut point comes from those positions, and
    /// only the final candidate is measured again (kerning against the
    /// ellipsis). The cut never separates a base character from a
    /// following combining mark, variation selector, emoji modifier or
    /// Hangul medial/final jamo, and never ends right after a zero-width
    /// joiner (a code-point heuristic, not full grapheme segmentation).
    pub fn ellipsize(&self, text: &str, px: f32, weight: Weight, max_w: f32) -> String {
        let (glyphs, total) = self.layout(text, px, weight);
        if total <= max_w {
            return text.to_owned();
        }
        let ell = self.measure(&ELLIPSIS.to_string(), px, weight);
        if ell > max_w || max_w.is_nan() {
            return String::new();
        }
        let chars: Vec<(usize, char)> = text.char_indices().collect();
        // glyphs[i].x = pen position where char i starts = width of
        // chars[..i] (rounded, without kerning against the ellipsis), so
        // start two characters later and let the measured check step back.
        let mut n = glyphs
            .iter()
            .rposition(|g| g.x + ell <= max_w)
            .map_or(0, |i| (i + 2).min(chars.len() - 1));
        loop {
            while n > 0 && !cut_ok(&chars, n) {
                n -= 1;
            }
            let mut s = text[..chars.get(n).map_or(text.len(), |c| c.0)].to_owned();
            s.push(ELLIPSIS);
            if n == 0 || self.measure(&s, px, weight) <= max_w {
                return s;
            }
            n -= 1;
        }
    }
}

/// Code points that continue the previous character (heuristic grapheme
/// extension set): combining marks, variation selectors, emoji modifiers
/// and tags, Hangul medial vowels and final consonants, ZWJ.
fn is_continuation(c: char) -> bool {
    matches!(c as u32,
        0x0300..=0x036F
            | 0x0483..=0x0489
            | 0x0591..=0x05BD
            | 0x0610..=0x061A
            | 0x064B..=0x065F
            | 0x0E31 | 0x0E34..=0x0E3A | 0x0E47..=0x0E4E
            | 0x1160..=0x11FF
            | 0x1AB0..=0x1AFF
            | 0x1DC0..=0x1DFF
            | 0x200C..=0x200D
            | 0x20D0..=0x20FF
            | 0x302A..=0x302F
            | 0x3099..=0x309A
            | 0xD7B0..=0xD7FF
            | 0xFE00..=0xFE0F
            | 0xFE20..=0xFE2F
            | 0x1F3FB..=0x1F3FF
            | 0xE0020..=0xE007F
            | 0xE0100..=0xE01EF)
}

/// May the text be cut before char `n`?
fn cut_ok(chars: &[(usize, char)], n: usize) -> bool {
    if n == 0 || n >= chars.len() {
        return true;
    }
    !is_continuation(chars[n].1) && chars[n - 1].1 != '\u{200D}'
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_fonts_cover_the_english_catalog() {
        let f = FontSet::embedded();
        for ch in crate::i18n::EN_FTL.chars().filter(|c| !c.is_control()) {
            assert_ne!(f.font(0).lookup_glyph_index(ch), 0, "missing {ch:?}");
            assert_ne!(f.font(1).lookup_glyph_index(ch), 0, "missing {ch:?}");
        }
        assert_ne!(f.font(0).lookup_glyph_index(ELLIPSIS), 0);
        assert!(FONT_LICENSE.contains("SIL OPEN FONT LICENSE Version 1.1"));
    }

    #[test]
    fn measure_scales_and_ellipsize_fits() {
        let f = FontSet::embedded();
        let a = f.measure("Recommended actions", 14.0, Weight::Regular);
        let b = f.measure("Recommended actions", 28.0, Weight::Regular);
        assert!((b / a - 2.0).abs() < 0.05, "{a} {b}");
        let s = f.ellipsize("bulwark_of_faith → enemy 4", 14.0, Weight::Regular, 60.0);
        assert!(
            s.ends_with('…') && f.measure(&s, 14.0, Weight::Regular) <= 60.0,
            "{s}"
        );
        assert_eq!(f.ellipsize("ok", 14.0, Weight::Regular, 500.0), "ok");
        assert_eq!(f.ellipsize("ok", 14.0, Weight::Regular, 0.5), "");
        assert_eq!(f.ellipsize("ok", 14.0, Weight::Regular, f32::NAN), "");
    }

    /// Review m-6: a 20,000-character label took 5.5 s (quadratic). The
    /// linear version must handle it quickly even in a debug build, and
    /// give the same answer as the reference (longest prefix that fits).
    #[test]
    fn ellipsize_is_linear_and_matches_the_reference() {
        let f = FontSet::embedded();
        let long: String = "bulwark_of_faith ".repeat(1200);
        let t = std::time::Instant::now();
        let s = f.ellipsize(&long, 14.0, Weight::Regular, 300.0);
        assert!(t.elapsed().as_secs_f32() < 3.0, "{:?}", t.elapsed());
        assert!(s.ends_with('…') && f.measure(&s, 14.0, Weight::Regular) <= 300.0);
        // Reference: the longest char prefix + "…" that fits.
        let text = "smite → enemy 1 (stunning_blow)";
        for max_w in [20.0, 45.0, 80.0, 120.0, 150.0] {
            let got = f.ellipsize(text, 14.0, Weight::Regular, max_w);
            let chars: Vec<char> = text.chars().collect();
            let want = (0..chars.len())
                .rev()
                .map(|n| chars[..n].iter().chain(['…'].iter()).collect::<String>())
                .find(|c| f.measure(c, 14.0, Weight::Regular) <= max_w)
                .unwrap_or_default();
            assert_eq!(got, want, "{max_w}");
        }
    }

    #[test]
    fn ellipsize_keeps_combining_marks_with_their_base() {
        let f = FontSet::embedded();
        // "e" + combining acute, repeated: a cut must never strand the mark.
        let text = "e\u{301}".repeat(40);
        for max_w in [10.0f32, 20.0, 33.0, 47.0, 60.0] {
            let s = f.ellipsize(&text, 14.0, Weight::Regular, max_w);
            let body = s.trim_end_matches('…');
            assert!(!body.ends_with('e'), "{max_w}: cut before a combining mark");
        }
        // Decomposed Hangul (L V T jamo) is not cut inside a syllable.
        let jamo = "\u{1100}\u{1161}\u{11A8}".repeat(20);
        let s = f.ellipsize(&jamo, 14.0, Weight::Regular, 40.0);
        let body: Vec<char> = s.trim_end_matches('…').chars().collect();
        assert!(body.len().is_multiple_of(3), "{body:?}");
    }

    #[test]
    fn hangul_uses_a_fallback_only_when_present() {
        let f = FontSet::embedded();
        // No fallback: the primary (missing-glyph box) is used, no panic.
        assert_eq!(f.pick('전', Weight::Regular), 0);
        assert_eq!(f.pick('A', Weight::SemiBold), 1);
    }
}
