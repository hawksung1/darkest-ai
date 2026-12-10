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

    /// `text`, cut at a character boundary and ended with "…" so it fits in
    /// `max_w`. Returns an empty string if not even the ellipsis fits.
    pub fn ellipsize(&self, text: &str, px: f32, weight: Weight, max_w: f32) -> String {
        if self.measure(text, px, weight) <= max_w {
            return text.to_owned();
        }
        let chars: Vec<char> = text.chars().collect();
        for n in (0..chars.len()).rev() {
            let s: String = chars[..n]
                .iter()
                .chain(std::iter::once(&ELLIPSIS))
                .collect();
            if self.measure(&s, px, weight) <= max_w {
                return s;
            }
        }
        String::new()
    }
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
    }

    #[test]
    fn hangul_uses_a_fallback_only_when_present() {
        let f = FontSet::embedded();
        // No fallback: the primary (missing-glyph box) is used, no panic.
        assert_eq!(f.pick('전', Weight::Regular), 0);
        assert_eq!(f.pick('A', Weight::SemiBold), 1);
    }
}
