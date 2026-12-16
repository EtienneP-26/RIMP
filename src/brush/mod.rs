//! Brush stamps: soft disks.

pub mod dab;
pub mod stroke;

use crate::core::{Pixel, Raster, blend_normal};
use dab::dab_alpha;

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

    /// Checks a disk past the edges does not panic.
    #[test]
    fn disk_overflowing_edges_does_not_panic() {
        let mut image = empty(5, 5);
        stamp_disk(&mut image, (-3.0, 100.0), 10.0, 1.0, BLACK);
        stamp_disk(&mut image, (0.0, 0.0), 3.0, 1.0, BLACK);
        assert_eq!(image.get(0, 0), Some(BLACK));
    }
}
