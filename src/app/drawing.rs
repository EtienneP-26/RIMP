//! The image being painted and the stroke in progress.

use crate::brush::stroke::{Dab, Sample, StrokeEngine};
use crate::brush::{Tool, stamp_disk, stamp_hard_disk};
use crate::core::{Pixel, Raster};
use crate::io::pixels_to_rgba8;
use glam::Vec2;

/// Radius of the brush, in canvas pixels, at full pressure.
const MAX_RADIUS: f32 = 8.0;

/// Share of the brush radius that is fully opaque.
const HARDNESS: f32 = 0.8;

/// Color of a blank image.
const PAPER: Pixel = Pixel {
    r: 1.0,
    g: 1.0,
    b: 1.0,
    a: 1.0,
};

/// Color of the brush.
const INK: Pixel = Pixel {
    r: 0.05,
    g: 0.05,
    b: 0.07,
    a: 1.0,
};

/// A changed rectangle `(x, y, width, height)` and its RGBA8 bytes.
pub type TileUpdate = ((usize, usize, usize, usize), Vec<u8>);

/// The image, the engine shaping the stroke in progress and the tool painting it.
pub struct Drawing {
    raster: Raster,
    engine: StrokeEngine,
    tool: Tool,
}

impl Drawing {
    /// Creates a blank white image, painted with the brush.
    pub fn new(width: usize, height: usize) -> Self {
        Self {
            raster: Raster::new(width, height, PAPER),
            engine: StrokeEngine::new(MAX_RADIUS),
            tool: Tool::default(),
        }
    }

    /// Returns the tool in use.
    pub fn tool(&self) -> Tool {
        self.tool
    }

    /// Picks the tool for the next dabs.
    pub fn set_tool(&mut self, tool: Tool) {
        self.tool = tool;
    }

    /// Returns the image size as `(width, height)`.
    pub fn size(&self) -> (usize, usize) {
        (self.raster.width(), self.raster.height())
    }

    /// Returns the image as RGBA8 bytes.
    pub fn to_rgba8(&self) -> Vec<u8> {
        pixels_to_rgba8(&self.raster.pixels())
    }

    /// Drains the tiles painted since the last call, with their RGBA8 bytes.
    pub fn take_dirty_rgba8(&mut self) -> Vec<TileUpdate> {
        let rects = self.raster.take_dirty();
        rects
            .into_iter()
            .map(|rect| self.tile_update(rect))
            .collect()
    }

    /// Paints at a point, joined to the previous point of the stroke.
    pub fn paint(&mut self, point: (f32, f32), pressure: f32) {
        let sample = Sample {
            pos: Vec2::new(point.0, point.1),
            pressure: clean_pressure(pressure),
        };
        for dab in self.engine.push(sample) {
            self.stamp(dab);
        }
    }

    /// Paints one dab with the current tool.
    fn stamp(&mut self, dab: Dab) {
        let center = (dab.pos.x, dab.pos.y);
        match self.tool {
            Tool::Brush => stamp_disk(&mut self.raster, center, dab.radius, HARDNESS, INK),
            Tool::Pencil => stamp_hard_disk(&mut self.raster, center, dab.radius, INK),
        }
    }

    /// Ends the stroke: the next `paint` starts a new one.
    pub fn lift(&mut self) {
        self.engine.end();
    }

    /// Builds the RGBA8 update of one rectangle.
    fn tile_update(&self, (x, y, w, h): (usize, usize, usize, usize)) -> TileUpdate {
        let pixels = self.raster.region(x, y, w, h);
        ((x, y, w, h), pixels_to_rgba8(&pixels))
    }
}

/// Converts a screen position into an image position by simple scaling.
pub fn screen_to_image(position: (f32, f32), screen: (f32, f32), image: (f32, f32)) -> (f32, f32) {
    (
        position.0 * image.0 / screen.0.max(1.0),
        position.1 * image.1 / screen.1.max(1.0),
    )
}

/// Clamps a pressure to `0..=1`; NaN counts as full pressure.
fn clean_pressure(pressure: f32) -> f32 {
    if pressure.is_nan() {
        1.0
    } else {
        pressure.clamp(0.0, 1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Tells whether the pixel is (nearly) solid ink.
    fn is_ink(drawing: &Drawing, x: usize, y: usize) -> bool {
        drawing.raster.get(x, y).is_some_and(|p| p.r < 0.2)
    }

    /// Tells whether the pixel at `(x, y)` received any ink.
    fn is_touched(drawing: &Drawing, x: usize, y: usize) -> bool {
        drawing.raster.get(x, y).is_some_and(|p| p.r < PAPER.r)
    }

    /// Asserts that every point sampled 0.5 px apart on the segment received ink.
    fn assert_line_inked(drawing: &Drawing, from: (f32, f32), to: (f32, f32)) {
        let length = (to.0 - from.0).hypot(to.1 - from.1);
        let steps = (length / 0.5).ceil() as usize;
        for i in 0..=steps {
            let t = i as f32 / steps as f32;
            let x = from.0 + (to.0 - from.0) * t;
            let y = from.1 + (to.1 - from.1) * t;
            let (px, py) = (x.floor() as usize, y.floor() as usize);
            assert!(is_touched(drawing, px, py), "hole at ({x}, {y})");
        }
    }

    /// A new image is white.
    #[test]
    fn new_image_is_white() {
        let drawing = Drawing::new(10, 10);
        assert_eq!(drawing.raster.get(5, 5), Some(PAPER));
        assert_eq!(drawing.size(), (10, 10));
    }

    /// Painting marks the pixel under the pen.
    #[test]
    fn paint_marks_pixel_under_pen() {
        let mut drawing = Drawing::new(50, 50);
        drawing.paint((25.5, 25.5), 1.0);
        assert!(is_ink(&drawing, 25, 25));
    }

    /// Points of one stroke are joined.
    #[test]
    fn paint_joins_points_of_same_stroke() {
        let mut drawing = Drawing::new(60, 20);
        drawing.paint((10.5, 10.5), 1.0);
        drawing.paint((50.5, 10.5), 1.0);
        assert!((10..51).all(|x| is_ink(&drawing, x, 10)));
    }

    /// Lifting the pen ends the stroke.
    #[test]
    fn lift_ends_stroke() {
        let mut drawing = Drawing::new(60, 20);
        drawing.paint((10.5, 10.5), 1.0);
        drawing.lift();
        drawing.paint((50.5, 10.5), 1.0);
        assert!(!is_ink(&drawing, 30, 10));
    }

    /// A fast two-event stroke marks every pixel along the line.
    #[test]
    fn fast_stroke_is_continuous() {
        let mut drawing = Drawing::new(200, 20);
        drawing.paint((10.5, 10.5), 1.0);
        drawing.paint((180.5, 10.5), 1.0);
        assert!((10..181).all(|x| is_ink(&drawing, x, 10)));
    }

    /// A single long jump at full pressure leaves no hole on its centre line.
    #[test]
    fn long_jump_leaves_no_hole() {
        let mut drawing = Drawing::new(420, 320);
        drawing.paint((10.5, 10.5), 1.0);
        drawing.paint((390.5, 290.5), 1.0);
        assert_line_inked(&drawing, (10.5, 10.5), (390.5, 290.5));
    }

    /// Long jumps with pressure rising from 0.1 to 1 leave no hole.
    #[test]
    fn varying_pressure_jumps_leave_no_hole() {
        let points = [
            ((10.5, 10.5), 0.1),
            ((110.5, 60.5), 0.4),
            ((210.5, 160.5), 0.7),
            ((390.5, 290.5), 1.0),
        ];
        let mut drawing = Drawing::new(420, 320);
        for (point, pressure) in points {
            drawing.paint(point, pressure);
        }
        for pair in points.windows(2) {
            assert_line_inked(&drawing, pair[0].0, pair[1].0);
        }
    }

    /// A zig-zag of large jumps leaves no hole on any of its segments.
    #[test]
    fn zig_zag_jumps_leave_no_hole() {
        let points = [(10.5, 10.5), (390.5, 290.5), (10.5, 290.5), (390.5, 10.5)];
        let mut drawing = Drawing::new(420, 320);
        for point in points {
            drawing.paint(point, 1.0);
        }
        for pair in points.windows(2) {
            assert_line_inked(&drawing, pair[0], pair[1]);
        }
    }

    /// Counts the pixels that are neither paper nor solid ink.
    fn partial_pixels(drawing: &Drawing) -> usize {
        let pixels = drawing.raster.pixels();
        pixels.iter().filter(|p| **p != PAPER && **p != INK).count()
    }

    /// The brush is the default tool.
    #[test]
    fn brush_is_default_tool() {
        assert_eq!(Drawing::new(4, 4).tool(), Tool::Brush);
    }

    /// The brush leaves soft edges, the pencil none.
    #[test]
    fn pencil_leaves_no_soft_edge() {
        let stroke = |tool| {
            let mut drawing = Drawing::new(120, 60);
            drawing.set_tool(tool);
            drawing.paint((10.3, 12.7), 1.0);
            drawing.paint((100.6, 45.2), 0.6);
            drawing
        };
        assert!(partial_pixels(&stroke(Tool::Brush)) > 0);
        let pencil = stroke(Tool::Pencil);
        assert_eq!(partial_pixels(&pencil), 0);
        assert_line_inked(&pencil, (10.3, 12.7), (100.6, 45.2));
    }

    /// Pressure varies the width along a segment.
    #[test]
    fn pressure_varies_along_segment() {
        let mut drawing = Drawing::new(200, 40);
        drawing.paint((10.5, 20.5), 1.0);
        drawing.paint((180.5, 20.5), 0.1);
        assert!(is_ink(&drawing, 20, 14));
        assert!(!is_ink(&drawing, 170, 14));
    }

    /// NaN pressure counts as full pressure.
    #[test]
    fn nan_pressure_is_full_pressure() {
        assert_eq!(clean_pressure(f32::NAN), 1.0);
    }

    /// Out-of-range pressure is clamped.
    #[test]
    fn out_of_range_pressure_is_clamped() {
        assert_eq!(clean_pressure(3.0), 1.0);
        assert_eq!(clean_pressure(-1.0), 0.0);
    }

    /// Screen positions are scaled onto the image.
    #[test]
    fn screen_to_image_scales() {
        let point = screen_to_image((400.0, 300.0), (800.0, 600.0), (1024.0, 768.0));
        assert_eq!(point, (512.0, 384.0));
    }

    /// RGBA8 output has four bytes per pixel.
    #[test]
    fn rgba8_has_expected_size() {
        assert_eq!(Drawing::new(4, 3).to_rgba8().len(), 4 * 3 * 4);
    }
}
