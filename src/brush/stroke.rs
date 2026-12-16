//! Pure stroke engine: turns input samples into evenly spaced dabs.

use glam::Vec2;

/// Smallest distance between two dabs, in pixels.
const MIN_SPACING: f32 = 1.0;
/// Spacing as a fraction of the dab diameter.
const SPACING_RATIO: f32 = 0.1;

/// One input point of a stroke.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sample {
    pub pos: Vec2,
    pub pressure: f32,
}

/// One brush stamp to paint.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Dab {
    pub pos: Vec2,
    pub radius: f32,
}

/// Emits dabs along a stroke with a constant spacing.
#[derive(Debug, Clone)]
pub struct StrokeEngine {
    max_radius: f32,
    last: Option<Sample>,
    until_next: f32,
}

impl StrokeEngine {
    /// Creates an engine whose dabs never exceed `max_radius`.
    pub fn new(max_radius: f32) -> Self {
        Self {
            max_radius,
            last: None,
            until_next: 0.0,
        }
    }

    /// Starts a stroke and returns its first dab.
    pub fn begin(&mut self, sample: Sample) -> Vec<Dab> {
        self.last = Some(sample);
        let dab = self.dab_at(sample.pos, sample.pressure);
        self.until_next = Self::spacing(dab.radius);
        vec![dab]
    }

    /// Adds a sample and returns the dabs between the previous one and it.
    pub fn push(&mut self, sample: Sample) -> Vec<Dab> {
        let Some(from) = self.last else {
            return self.begin(sample);
        };
        let length = from.pos.distance(sample.pos);
        if length <= 0.0 {
            self.last = Some(sample);
            return Vec::new();
        }
        let dabs = self.dabs_along(from, sample, length);
        self.last = Some(sample);
        dabs
    }

    /// Ends the current stroke and forgets its state.
    pub fn end(&mut self) {
        self.last = None;
        self.until_next = 0.0;
    }

    /// Walks the segment, emitting a dab each time the spacing is reached.
    fn dabs_along(&mut self, from: Sample, to: Sample, length: f32) -> Vec<Dab> {
        let mut dabs = Vec::new();
        let mut d = self.until_next;
        while d <= length {
            let t = d / length;
            let dab = self.dab_at(
                from.pos.lerp(to.pos, t),
                lerp(from.pressure, to.pressure, t),
            );
            d += Self::spacing(dab.radius);
            dabs.push(dab);
        }
        self.until_next = d - length;
        dabs
    }

    /// Builds the dab for a position and a pressure.
    fn dab_at(&self, pos: Vec2, pressure: f32) -> Dab {
        Dab {
            pos,
            radius: self.max_radius * pressure,
        }
    }

    /// Returns the distance to keep between dabs of the given radius.
    fn spacing(radius: f32) -> f32 {
        (radius * 2.0 * SPACING_RATIO).max(MIN_SPACING)
    }
}

/// Linear interpolation between two values.
fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Builds a sample on the x axis.
    fn at(x: f32, pressure: f32) -> Sample {
        Sample {
            pos: Vec2::new(x, 0.0),
            pressure,
        }
    }

    /// Checks dabs on a long straight segment are evenly spaced.
    #[test]
    fn spacing_respected_on_long_segment() {
        let mut engine = StrokeEngine::new(50.0);
        let mut dabs = engine.begin(at(0.0, 1.0));
        dabs.extend(engine.push(at(100.0, 1.0)));
        assert_eq!(dabs.len(), 11);
        for pair in dabs.windows(2) {
            assert!((pair[1].pos.x - pair[0].pos.x - 10.0).abs() < 1e-3);
        }
    }

    /// Checks the pressure is interpolated along the segment.
    #[test]
    fn pressure_is_interpolated() {
        let mut engine = StrokeEngine::new(10.0);
        engine.begin(at(0.0, 0.0));
        let dabs = engine.push(at(100.0, 1.0));
        let last = dabs.last().unwrap();
        assert!((last.radius - 10.0 * last.pos.x / 100.0).abs() < 1e-3);
        assert!(dabs.first().unwrap().radius < last.radius);
    }

    /// Checks many tiny segments give the same spacing as one long one.
    #[test]
    fn tiny_segments_carry_the_distance() {
        let mut engine = StrokeEngine::new(50.0);
        let mut dabs = engine.begin(at(0.0, 1.0));
        for i in 1..=100 {
            dabs.extend(engine.push(at(i as f32, 1.0)));
        }
        assert_eq!(dabs.len(), 11);
        assert!((dabs[10].pos.x - 100.0).abs() < 1e-3);
    }

    /// Checks a zero-length push emits nothing.
    #[test]
    fn zero_length_push_emits_nothing() {
        let mut engine = StrokeEngine::new(10.0);
        engine.begin(at(5.0, 1.0));
        assert!(engine.push(at(5.0, 1.0)).is_empty());
    }

    /// Checks end resets so the next push starts a new stroke.
    #[test]
    fn end_resets_the_stroke() {
        let mut engine = StrokeEngine::new(10.0);
        engine.begin(at(0.0, 1.0));
        engine.end();
        assert_eq!(engine.push(at(30.0, 1.0)).len(), 1);
    }
}
