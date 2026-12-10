//! Software renderer: draws a [`Scene`] into a premultiplied RGBA
//! [`Pixmap`] with tiny-skia (shapes) and fontdue (glyph coverage). CPU only,
//! no GPU; the bitmap is what the Win32 layer hands to
//! `UpdateLayeredWindow` (after an RGBA -> BGRA swap).

use std::collections::HashMap;

use fontdue::Metrics;
use tiny_skia::{FillRule, Paint, Path, PathBuilder, Pixmap, Rect, Stroke, Transform};

use crate::geom::PxRect;
use crate::layout::{Item, Rgba, Scene};
use crate::text::FontSet;

/// Most glyph bitmaps kept between frames. Keys include the pixel size, so
/// every new scale (window resize, DPI change) adds entries; when the
/// cache is full it is cleared (one frame re-rasterizes what it needs).
/// About 2 x 26 glyphs per size in practice, so this holds many sizes.
pub const GLYPH_CACHE_MAX: usize = 4096;

/// Renders scenes; keeps a bounded glyph cache between frames.
#[derive(Debug)]
pub struct Renderer {
    fonts: FontSet,
    glyphs: HashMap<(usize, u16, u32), (Metrics, Vec<u8>)>,
    cache_max: usize,
}

fn paint(c: Rgba) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color_rgba8(c.0, c.1, c.2, c.3);
    p.anti_alias = true;
    p
}

fn rounded_rect(r: PxRect, radius: f32) -> Option<Path> {
    let rad = radius.min(r.w / 2.0).min(r.h / 2.0).max(0.0);
    if rad < 0.5 {
        return Some(PathBuilder::from_rect(Rect::from_xywh(r.x, r.y, r.w, r.h)?));
    }
    // Cubic approximation of quarter circles.
    let k = rad * 0.552_284_8;
    let (x0, y0, x1, y1) = (r.x, r.y, r.right(), r.bottom());
    let mut pb = PathBuilder::new();
    pb.move_to(x0 + rad, y0);
    pb.line_to(x1 - rad, y0);
    pb.cubic_to(x1 - rad + k, y0, x1, y0 + rad - k, x1, y0 + rad);
    pb.line_to(x1, y1 - rad);
    pb.cubic_to(x1, y1 - rad + k, x1 - rad + k, y1, x1 - rad, y1);
    pb.line_to(x0 + rad, y1);
    pb.cubic_to(x0 + rad - k, y1, x0, y1 - rad + k, x0, y1 - rad);
    pb.line_to(x0, y0 + rad);
    pb.cubic_to(x0, y0 + rad - k, x0 + rad - k, y0, x0 + rad, y0);
    pb.close();
    pb.finish()
}

impl Renderer {
    pub fn new(fonts: FontSet) -> Self {
        Renderer {
            fonts,
            glyphs: HashMap::new(),
            cache_max: GLYPH_CACHE_MAX,
        }
    }

    /// Same, with another glyph cache bound (at least 1).
    pub fn with_glyph_cache_max(fonts: FontSet, max: usize) -> Self {
        Renderer {
            cache_max: max.max(1),
            ..Renderer::new(fonts)
        }
    }

    pub fn fonts(&self) -> &FontSet {
        &self.fonts
    }

    /// Glyph bitmaps currently cached (at most the bound, by default
    /// [`GLYPH_CACHE_MAX`]).
    pub fn glyph_cache_len(&self) -> usize {
        self.glyphs.len()
    }

    /// Draws `scene` on a transparent bitmap of the scene's size. Returns
    /// `None` for a zero-sized scene.
    pub fn render(&mut self, scene: &Scene) -> Option<Pixmap> {
        let mut pm = Pixmap::new(scene.width, scene.height)?;
        for item in &scene.items {
            match item {
                Item::Rect {
                    rect,
                    radius,
                    fill,
                    stroke,
                } => {
                    let Some(path) = rounded_rect(*rect, *radius) else {
                        continue;
                    };
                    if let Some(f) = fill {
                        pm.fill_path(
                            &path,
                            &paint(*f),
                            FillRule::Winding,
                            Transform::identity(),
                            None,
                        );
                    }
                    if let Some((c, w)) = stroke {
                        let st = Stroke {
                            width: *w,
                            ..Stroke::default()
                        };
                        pm.stroke_path(&path, &paint(*c), &st, Transform::identity(), None);
                    }
                }
                Item::Text {
                    x,
                    baseline,
                    text,
                    px,
                    weight,
                    color,
                    ..
                } => self.draw_text(&mut pm, text, *x, *baseline, *px, *weight, *color),
            }
        }
        Some(pm)
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_text(
        &mut self,
        pm: &mut Pixmap,
        text: &str,
        x: f32,
        baseline: f32,
        px: f32,
        weight: crate::text::Weight,
        color: Rgba,
    ) {
        let (glyphs, _) = self.fonts.layout(text, px, weight);
        let (pw, ph) = (pm.width() as i64, pm.height() as i64);
        let stride = pm.width() as usize * 4;
        let data = pm.data_mut();
        let ca = u32::from(color.3);
        for g in glyphs {
            let key = (g.font, g.glyph, px.to_bits());
            if self.glyphs.len() >= self.cache_max && !self.glyphs.contains_key(&key) {
                self.glyphs.clear();
            }
            let fonts = &self.fonts;
            let (m, cov) = self
                .glyphs
                .entry(key)
                .or_insert_with(|| fonts.font(g.font).rasterize_indexed(g.glyph, px));
            if m.width == 0 || m.height == 0 {
                continue;
            }
            // fontdue: ymin is the offset of the bitmap's bottom edge from
            // the baseline (up = positive).
            let gx = (x + g.x).round() as i64 + i64::from(m.xmin);
            let gy = baseline.round() as i64 - m.height as i64 - i64::from(m.ymin);
            for row in 0..m.height {
                let py = gy + row as i64;
                if py < 0 || py >= ph {
                    continue;
                }
                for col in 0..m.width {
                    let pxx = gx + col as i64;
                    if pxx < 0 || pxx >= pw {
                        continue;
                    }
                    let c = u32::from(cov[row * m.width + col]);
                    if c == 0 {
                        continue;
                    }
                    // Source alpha (0..255) = coverage x color alpha.
                    let sa = (c * ca + 127) / 255;
                    let i = py as usize * stride + pxx as usize * 4;
                    let inv = 255 - sa;
                    let src = [color.0, color.1, color.2];
                    for k in 0..3 {
                        let s = (u32::from(src[k]) * sa + 127) / 255;
                        let d = u32::from(data[i + k]);
                        data[i + k] = (s + (d * inv + 127) / 255).min(255) as u8;
                    }
                    let d = u32::from(data[i + 3]);
                    data[i + 3] = (sa + (d * inv + 127) / 255).min(255) as u8;
                }
            }
        }
    }
}

/// Premultiplied BGRA bytes (what a 32-bit top-down DIB for
/// `UpdateLayeredWindow` expects) from a premultiplied RGBA pixmap.
pub fn to_bgra_premultiplied(pm: &Pixmap) -> Vec<u8> {
    let mut out = pm.data().to_vec();
    for px in out.as_chunks_mut::<4>().0 {
        px.swap(0, 2);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::anchors::AnchorSet;
    use crate::i18n::Catalog;
    use crate::layout::{LayoutOptions, layout};
    use crate::model::HudModel;

    #[test]
    fn renders_opaque_panel_and_transparent_rest() {
        let fonts = FontSet::embedded();
        let sc = layout(
            &HudModel::sample(),
            &Catalog::english(),
            &fonts,
            &AnchorSet::none(),
            1280,
            720,
            &LayoutOptions::default(),
        );
        let pm = Renderer::new(fonts).render(&sc).expect("pixmap");
        // A corner far from the panel is fully transparent.
        assert_eq!(pm.pixel(5, 715).expect("px").alpha(), 0);
        // The panel interior is mostly opaque.
        let (cx, cy) = (
            (sc.panel.x + sc.panel.w / 2.0) as u32,
            (sc.panel.y + sc.panel.h - 4.0) as u32,
        );
        assert!(pm.pixel(cx, cy).expect("px").alpha() > 150);
        // Premultiplied invariant: no channel exceeds alpha.
        for p in pm.pixels() {
            assert!(p.red() <= p.alpha() && p.green() <= p.alpha() && p.blue() <= p.alpha());
        }
        let bgra = to_bgra_premultiplied(&pm);
        assert_eq!(bgra.len(), 1280 * 720 * 4);
        let i = (cy as usize * 1280 + cx as usize) * 4;
        assert_eq!(bgra[i], pm.data()[i + 2]);
    }

    /// Review m-8: the glyph cache must not grow with every new scale, and
    /// clearing it must not change the output.
    #[test]
    fn glyph_cache_stays_bounded_across_scales() {
        let fonts = FontSet::embedded();
        let mut small = Renderer::with_glyph_cache_max(fonts.clone(), 40);
        let mut big = Renderer::new(fonts.clone());
        for h in [360u32, 480, 600, 720, 900, 1080] {
            let sc = layout(
                &HudModel::sample(),
                &Catalog::english(),
                &fonts,
                &AnchorSet::none(),
                h * 16 / 9,
                h,
                &LayoutOptions::default(),
            );
            let a = small.render(&sc).expect("pixmap");
            let b = big.render(&sc).expect("pixmap");
            assert!(small.glyph_cache_len() <= 40);
            assert_eq!(a.data(), b.data());
        }
        assert!(big.glyph_cache_len() > 40);
        assert!(big.glyph_cache_len() <= GLYPH_CACHE_MAX);
    }

    #[test]
    fn zero_sized_scene_gives_none() {
        let fonts = FontSet::embedded();
        let mut sc = layout(
            &HudModel::empty(),
            &Catalog::english(),
            &fonts,
            &AnchorSet::none(),
            100,
            100,
            &LayoutOptions::default(),
        );
        sc.width = 0;
        assert!(Renderer::new(fonts).render(&sc).is_none());
    }
}
