//! Resolution-independent geometry: normalized rects inside the game's
//! reference frame, the frame inside the client area (stretch or
//! letterbox/pillarbox), and the frame fit from calibration points.

/// A rectangle in normalized frame coordinates (0..1 on both axes, origin
/// top-left of the game's reference frame).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl NRect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        NRect { x, y, w, h }
    }

    pub fn center(&self) -> (f32, f32) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }
}

/// A rectangle in pixels of the overlay bitmap (origin = top-left of the
/// game's client area, physical pixels).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PxRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl PxRect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        PxRect { x, y, w, h }
    }

    pub fn right(&self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }

    /// Whether `self` lies inside `outer` (with a tolerance of `eps` px).
    pub fn inside(&self, outer: &PxRect, eps: f32) -> bool {
        self.x >= outer.x - eps
            && self.y >= outer.y - eps
            && self.right() <= outer.right() + eps
            && self.bottom() <= outer.bottom() + eps
    }

    pub fn intersects(&self, o: &PxRect) -> bool {
        self.x < o.right() && o.x < self.right() && self.y < o.bottom() && o.y < self.bottom()
    }
}

/// How the game maps its UI into the client area. Which one DD1 uses at
/// non-16:9 aspect ratios is unconfirmed (experiment E5d); `Stretch` is the
/// neutral default until then.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum AspectPolicy {
    /// The frame is the whole client area.
    Stretch,
    /// The frame has this aspect ratio (w/h), centered, with bars on the
    /// sides (pillarbox) or top/bottom (letterbox).
    Fit(f32),
}

/// Maps normalized frame coordinates to client pixels:
/// `px = origin + n * scale`, per axis.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrameTransform {
    pub origin_x: f32,
    pub origin_y: f32,
    pub scale_x: f32,
    pub scale_y: f32,
}

impl FrameTransform {
    /// The frame for a client area of `w` x `h` pixels under `policy`.
    pub fn for_client(w: f32, h: f32, policy: AspectPolicy) -> Self {
        match policy {
            AspectPolicy::Fit(aspect) if aspect > 0.0 && w > 0.0 && h > 0.0 => {
                let (fw, fh) = if w / h > aspect {
                    (h * aspect, h)
                } else {
                    (w, w / aspect)
                };
                FrameTransform {
                    origin_x: (w - fw) / 2.0,
                    origin_y: (h - fh) / 2.0,
                    scale_x: fw,
                    scale_y: fh,
                }
            }
            _ => FrameTransform {
                origin_x: 0.0,
                origin_y: 0.0,
                scale_x: w,
                scale_y: h,
            },
        }
    }

    pub fn point(&self, nx: f32, ny: f32) -> (f32, f32) {
        (
            self.origin_x + nx * self.scale_x,
            self.origin_y + ny * self.scale_y,
        )
    }

    pub fn rect(&self, r: NRect) -> PxRect {
        let (x, y) = self.point(r.x, r.y);
        PxRect::new(x, y, r.w * self.scale_x, r.h * self.scale_y)
    }

    /// The frame itself in client pixels.
    pub fn frame(&self) -> PxRect {
        self.rect(NRect::new(0.0, 0.0, 1.0, 1.0))
    }
}

/// Result of fitting a frame from observed anchor positions.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CalibrationFit {
    pub transform: FrameTransform,
    /// Largest distance in pixels between an observed point and the fitted
    /// position of its expected normalized point.
    pub max_residual_px: f32,
}

impl CalibrationFit {
    /// The fit is usable only if every point is within `tol_px`.
    pub fn accepted(&self, tol_px: f32) -> bool {
        self.max_residual_px.is_finite() && self.max_residual_px <= tol_px
    }
}

/// A calibration pair: (expected normalized point, observed client pixel point).
pub type CalPoint = ((f32, f32), (f32, f32));

/// Least-squares fit of `px = origin + n * scale` per axis from pairs of
/// (expected normalized point, observed client pixel point). Needs at least
/// two points with distinct coordinates on each axis; returns `None`
/// otherwise or for a non-positive scale. Recognition that produces the
/// observed points is later work (design 11.4); this is the math it feeds.
pub fn fit_frame(points: &[CalPoint]) -> Option<CalibrationFit> {
    let fit_axis = |sel: &dyn Fn(&CalPoint) -> (f32, f32)| -> Option<(f32, f32)> {
        let n = points.len() as f32;
        if points.len() < 2 {
            return None;
        }
        let (mut sx, mut sy, mut sxx, mut sxy) = (0.0f64, 0.0f64, 0.0f64, 0.0f64);
        for p in points {
            let (a, b) = sel(p);
            let (a, b) = (f64::from(a), f64::from(b));
            sx += a;
            sy += b;
            sxx += a * a;
            sxy += a * b;
        }
        let n = f64::from(n);
        let den = n * sxx - sx * sx;
        if den.abs() < 1e-9 {
            return None;
        }
        let scale = (n * sxy - sx * sy) / den;
        let origin = (sy - scale * sx) / n;
        (scale > 0.0).then_some((origin as f32, scale as f32))
    };
    let (ox, kx) = fit_axis(&|p| (p.0.0, p.1.0))?;
    let (oy, ky) = fit_axis(&|p| (p.0.1, p.1.1))?;
    let transform = FrameTransform {
        origin_x: ox,
        origin_y: oy,
        scale_x: kx,
        scale_y: ky,
    };
    let max_residual_px = points
        .iter()
        .map(|&((nx, ny), (px, py))| {
            let (fx, fy) = transform.point(nx, ny);
            ((fx - px).powi(2) + (fy - py).powi(2)).sqrt()
        })
        .fold(0.0f32, f32::max);
    Some(CalibrationFit {
        transform,
        max_residual_px,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pillarbox_on_ultrawide_and_letterbox_on_4_3() {
        let t = FrameTransform::for_client(2560.0, 1080.0, AspectPolicy::Fit(16.0 / 9.0));
        assert_eq!(t.frame(), PxRect::new(320.0, 0.0, 1920.0, 1080.0));
        let t = FrameTransform::for_client(1024.0, 768.0, AspectPolicy::Fit(16.0 / 9.0));
        assert_eq!(t.frame(), PxRect::new(0.0, 96.0, 1024.0, 576.0));
        let t = FrameTransform::for_client(2560.0, 1080.0, AspectPolicy::Stretch);
        assert_eq!(t.frame(), PxRect::new(0.0, 0.0, 2560.0, 1080.0));
    }

    #[test]
    fn same_anchor_lands_on_same_relative_spot_at_every_resolution() {
        let r = NRect::new(0.25, 0.5, 0.1, 0.2);
        for (w, h) in [(1280.0, 720.0), (1920.0, 1080.0), (3840.0, 2160.0)] {
            let p = FrameTransform::for_client(w, h, AspectPolicy::Stretch).rect(r);
            assert!((p.x / w - 0.25).abs() < 1e-6 && (p.h / h - 0.2).abs() < 1e-6);
        }
    }

    #[test]
    fn fit_recovers_a_known_transform_and_rejects_outliers() {
        let truth = FrameTransform::for_client(2560.0, 1080.0, AspectPolicy::Fit(16.0 / 9.0));
        let ns = [(0.1, 0.2), (0.9, 0.3), (0.5, 0.8), (0.3, 0.6)];
        let pts: Vec<_> = ns
            .iter()
            .map(|&(x, y)| ((x, y), truth.point(x, y)))
            .collect();
        let fit = fit_frame(&pts).expect("fit");
        assert!(fit.accepted(0.5), "{fit:?}");
        assert!((fit.transform.origin_x - 320.0).abs() < 0.01);
        let mut bad = pts.clone();
        bad[2].1.0 += 40.0;
        assert!(!fit_frame(&bad).expect("fit").accepted(5.0));
        assert!(fit_frame(&pts[..1]).is_none());
        assert!(fit_frame(&[((0.5, 0.1), (10.0, 10.0)), ((0.5, 0.9), (10.0, 90.0))]).is_none());
    }
}
