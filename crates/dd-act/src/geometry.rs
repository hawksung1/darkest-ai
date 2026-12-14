//! Layout space -> screen pixels. The registry's coordinates live on the
//! measured 1280x720 client (a 16:9 frame). A click needs the client
//! rectangle of the game window in **physical** screen pixels (the tool is
//! per-monitor-DPI-aware, checked by the host), and the client must be a
//! size whose layout was measured: today only 1280x720. Any other size
//! (also other 16:9 ones, a fullscreen mode, a stretched window) is
//! refused until `M-ACT-0` records it (dd-ui's `AnchorSet::dd1_for_client`
//! makes the same choice).

use crate::error::Refusal;

/// Width of the layout space.
pub const LAYOUT_W: f32 = 1280.0;
/// Height of the layout space.
pub const LAYOUT_H: f32 = 720.0;

/// Client sizes (physical pixels) whose layout has been measured.
pub const VERIFIED_CLIENT_SIZES: &[(u32, u32)] = &[(1280, 720)];

/// A rectangle in screen pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScreenRect {
    pub left: i32,
    pub top: i32,
    pub width: u32,
    pub height: u32,
}

impl ScreenRect {
    pub fn contains(&self, x: i32, y: i32) -> bool {
        let (x, y) = (i64::from(x), i64::from(y));
        x >= i64::from(self.left)
            && y >= i64::from(self.top)
            && x < i64::from(self.left) + i64::from(self.width)
            && y < i64::from(self.top) + i64::from(self.height)
    }
}

/// The game window's client area on the desktop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClientGeometry {
    /// Screen position of the client's top-left pixel.
    pub origin: (i32, i32),
    pub width: u32,
    pub height: u32,
}

impl ClientGeometry {
    pub fn rect(&self) -> ScreenRect {
        ScreenRect {
            left: self.origin.0,
            top: self.origin.1,
            width: self.width,
            height: self.height,
        }
    }

    /// Whether the layout was measured at this client size.
    pub fn verified_size(&self) -> bool {
        VERIFIED_CLIENT_SIZES.contains(&(self.width, self.height))
    }

    /// The screen pixel for layout point `(x, y)`. Refuses an unmeasured
    /// size, a non-finite or out-of-frame point, and a result outside the
    /// client.
    pub fn to_screen(&self, (x, y): (f32, f32)) -> Result<(i32, i32), Refusal> {
        if !self.verified_size() {
            return Err(Refusal::LayoutSizeUnverified {
                w: self.width,
                h: self.height,
            });
        }
        if !(x.is_finite() && y.is_finite())
            || !(0.0..LAYOUT_W).contains(&x)
            || !(0.0..LAYOUT_H).contains(&y)
        {
            return Err(Refusal::PointOutside);
        }
        let sx = self.width as f32 / LAYOUT_W;
        let sy = self.height as f32 / LAYOUT_H;
        let px = self.origin.0.saturating_add((x * sx).round() as i32);
        let py = self.origin.1.saturating_add((y * sy).round() as i32);
        if self.rect().contains(px, py) {
            Ok((px, py))
        } else {
            Err(Refusal::PointOutside)
        }
    }
}

/// Normalizes a screen pixel to the 0..=65535 range of an absolute mouse
/// event over `virtual_screen` (`MOUSEEVENTF_ABSOLUTE | VIRTUALDESK`): the
/// middle of the pixel, so that Windows' truncating conversion back lands
/// on the same pixel. `None` for an empty screen or a pixel outside it.
pub fn normalize_absolute(x: i32, y: i32, virtual_screen: ScreenRect) -> Option<(i32, i32)> {
    if virtual_screen.width == 0 || virtual_screen.height == 0 || !virtual_screen.contains(x, y) {
        return None;
    }
    let axis = |v: i32, origin: i32, size: u32| -> i32 {
        let k = i64::from(v) - i64::from(origin);
        let n = (2 * k + 1) * 65536 / (2 * i64::from(size));
        n.clamp(0, 65535) as i32
    };
    Some((
        axis(x, virtual_screen.left, virtual_screen.width),
        axis(y, virtual_screen.top, virtual_screen.height),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn geo(w: u32, h: u32) -> ClientGeometry {
        ClientGeometry {
            origin: (100, 50),
            width: w,
            height: h,
        }
    }

    #[test]
    fn maps_the_measured_size_by_offset() {
        let g = geo(1280, 720);
        assert_eq!(g.to_screen((0.0, 0.0)), Ok((100, 50)));
        assert_eq!(g.to_screen((370.5, 526.5)), Ok((471, 577)));
        assert_eq!(g.to_screen((1279.0, 719.0)), Ok((1379, 769)));
    }

    #[test]
    fn refuses_unmeasured_sizes_even_at_the_same_aspect() {
        for (w, h) in [(1920, 1080), (2560, 1440), (1280, 800), (1279, 720), (0, 0)] {
            assert_eq!(
                geo(w, h).to_screen((10.0, 10.0)),
                Err(Refusal::LayoutSizeUnverified { w, h })
            );
        }
    }

    #[test]
    fn refuses_points_outside_the_frame_or_not_finite() {
        let g = geo(1280, 720);
        for p in [
            (-0.5, 10.0),
            (1280.0, 10.0),
            (10.0, 720.0),
            (f32::NAN, 1.0),
            (1.0, f32::INFINITY),
        ] {
            assert_eq!(g.to_screen(p), Err(Refusal::PointOutside), "{p:?}");
        }
    }

    #[test]
    fn a_point_that_rounds_to_the_edge_is_still_inside() {
        // 719.6 rounds to 720: one pixel below the client -> refused.
        assert_eq!(
            geo(1280, 720).to_screen((10.0, 719.6)),
            Err(Refusal::PointOutside)
        );
    }

    #[test]
    fn normalization_round_trips_to_the_same_pixel() {
        for (left, top, w, h) in [
            (0, 0, 1920u32, 1080u32),
            (-1920, 0, 3840, 1080),
            (0, -200, 2560, 1640),
            (0, 0, 1280, 720),
        ] {
            let vs = ScreenRect {
                left,
                top,
                width: w,
                height: h,
            };
            for x in [left, left + 1, left + (w as i32) / 2, left + w as i32 - 1] {
                for y in [top, top + 7, top + h as i32 - 1] {
                    let (nx, ny) = normalize_absolute(x, y, vs).expect("inside");
                    assert!((0..=65535).contains(&nx) && (0..=65535).contains(&ny));
                    // Windows converts back with truncation
                    let bx = left + (i64::from(nx) * i64::from(w) / 65536) as i32;
                    let by = top + (i64::from(ny) * i64::from(h) / 65536) as i32;
                    assert_eq!((bx, by), (x, y), "{vs:?}");
                }
            }
        }
    }

    #[test]
    fn normalization_refuses_pixels_outside_the_screen() {
        let vs = ScreenRect {
            left: 0,
            top: 0,
            width: 1920,
            height: 1080,
        };
        assert_eq!(normalize_absolute(1920, 0, vs), None);
        assert_eq!(normalize_absolute(-1, 0, vs), None);
        assert_eq!(
            normalize_absolute(
                0,
                0,
                ScreenRect {
                    left: 0,
                    top: 0,
                    width: 0,
                    height: 5
                }
            ),
            None
        );
    }
}
