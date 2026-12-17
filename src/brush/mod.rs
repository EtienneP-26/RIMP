//! Brush stamps: soft disks for the brush, hard disks for the pencil.

pub mod dab;
pub mod stroke;

use crate::core::{Pixel, Raster, blend_normal};
use dab::dab_alpha;

/// The tip used to paint a stroke.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tool {
    /// Soft, anti-aliased edge.
    #[default]
    Brush,
    /// Hard edge: each pixel is fully inked or left untouched.
    Pencil,
}

/// Paints a hard disk with no anti-aliasing; the pixel under the centre is always inked.
pub fn stamp_hard_disk(image: &mut Raster, center: (f32, f32), radius: f32, color: Pixel) {
    let (cx, cy) = center;
    let reach = radius + 1.0;
    let x_range = clamp_range(cx - reach, cx + reach, image.width());
    let y_range = clamp_range(cy - reach, cy + reach, image.height());

    for y in y_range {
        for x in x_range.clone() {
            if hard_covers((x, y), center, radius) {
                blend_pixel(image, x, y, color);
            }
        }
    }
}

/// Tells whether pixel `(x, y)` is inside a hard disk or holds its centre.
fn hard_covers((x, y): (usize, usize), (cx, cy): (f32, f32), radius: f32) -> bool {
    let (px, py) = (x as f32, y as f32);
    let inside = (px + 0.5 - cx).hypot(py + 0.5 - cy) < radius;
    let holds_center = px == cx.floor() && py == cy.floor();
    inside || holds_center
}

/// Paints a soft disk of `radius` centred on `center`, composited over the image.
pub fn stamp_disk(
    image: &mut Raster,
    center: (f32, f32),
    radius: f32,
    hardness: f32,
    color: Pixel,
) {
    let (cx, cy) = center;
    let reach = radius + 1.0;
    let x_range = clamp_range(cx - reach, cx + reach, image.width());
    let y_range = clamp_range(cy - reach, cy + reach, image.height());

    for y in y_range {
        for x in x_range.clone() {
            let dist = (x as f32 + 0.5 - cx).hypot(y as f32 + 0.5 - cy);
            let coverage = dab_alpha(dist, radius, hardness);
            if coverage > 0.0 {
                blend_pixel(image, x, y, scaled(color, coverage));
            }
        }
    }
}

/// Composites `src` over the pixel at `(x, y)`.
fn blend_pixel(image: &mut Raster, x: usize, y: usize, src: Pixel) {
    if let Some(dst) = image.get(x, y) {
        image.set(x, y, blend_normal(src, dst));
    }
}

/// Scales a premultiplied pixel by a coverage factor.
fn scaled(p: Pixel, k: f32) -> Pixel {
    Pixel {
        r: p.r * k,
        g: p.g * k,
        b: p.b * k,
        a: p.a * k,
    }
}

/// Returns the pixel indices covered by `[min, max]`, kept inside `0..limit`.
fn clamp_range(min: f32, max: f32, limit: usize) -> std::ops::Range<usize> {
    let start = min.floor().max(0.0) as usize;
    let end = (max.ceil().max(0.0) as usize).min(limit);
    start..end
}

#[cfg(test)]
mod tests {
    use super::*;

    const BLACK: Pixel = Pixel {
        r: 0.0,
        g: 0.0,
        b: 0.0,
        a: 1.0,
    };

    /// Builds a transparent image of the given size.
    fn empty(width: usize, height: usize) -> Raster {
        Raster::new(width, height, Pixel::default())
    }

    /// Checks a disk paints its centre but not the corners.
    #[test]
    fn disk_paints_center_but_not_corners() {
        let mut image = empty(11, 11);
        stamp_disk(&mut image, (5.5, 5.5), 3.0, 1.0, BLACK);
        assert_eq!(image.get(5, 5), Some(BLACK));
        assert_eq!(image.get(0, 0), Some(Pixel::default()));
        assert_eq!(image.get(8, 8), Some(Pixel::default()));
    }

    /// Checks a bigger disk covers more pixels.
    #[test]
    fn bigger_disk_covers_more_pixels() {
        let count = |radius| {
            let mut image = empty(21, 21);
            stamp_disk(&mut image, (10.5, 10.5), radius, 1.0, BLACK);
            image.pixels().iter().filter(|p| **p == BLACK).count()
        };
        assert!(count(5.0) > count(2.0));
    }

    /// Checks a zero radius paints nothing.
    #[test]
    fn zero_radius_disk_paints_nothing() {
        let mut image = empty(5, 5);
        stamp_disk(&mut image, (2.5, 2.5), 0.0, 1.0, BLACK);
        assert_eq!(image, empty(5, 5));
    }

    /// Checks a hard disk only holds full ink or untouched pixels.
    #[test]
    fn hard_disk_has_no_partial_pixel() {
        let mut image = empty(21, 21);
        stamp_hard_disk(&mut image, (10.3, 9.7), 6.4, BLACK);
        let inked = image.pixels().iter().filter(|p| **p == BLACK).count();
        assert!(inked > 100);
        assert!(
            image
                .pixels()
                .iter()
                .all(|p| *p == BLACK || *p == Pixel::default())
        );
    }

    /// Checks a tiny hard disk still inks the pixel under its centre.
    #[test]
    fn tiny_hard_disk_inks_one_pixel() {
        let mut image = empty(5, 5);
        stamp_hard_disk(&mut image, (2.0, 3.0), 0.0, BLACK);
        assert_eq!(image.get(2, 3), Some(BLACK));
        let inked = image.pixels().iter().filter(|p| **p == BLACK).count();
        assert_eq!(inked, 1);
    }

    /// Checks a hard disk outside the image paints nothing.
    #[test]
    fn hard_disk_outside_paints_nothing() {
        let mut image = empty(5, 5);
        stamp_hard_disk(&mut image, (-3.0, -3.0), 1.0, BLACK);
        stamp_hard_disk(&mut image, (40.0, 2.0), 1.0, BLACK);
        assert_eq!(image, empty(5, 5));
    }

    /// Checks a disk past the edges does not panic.
    #[test]
    fn disk_overflowing_edges_does_not_panic() {
        let mut image = empty(5, 5);
        stamp_disk(&mut image, (-3.0, 100.0), 10.0, 1.0, BLACK);
        stamp_disk(&mut image, (0.0, 0.0), 3.0, 1.0, BLACK);
        assert_eq!(image.get(0, 0), Some(BLACK));
    }
}
