//! Coverage of a round dab: solid core, smooth anti-aliased edge.

/// Minimum width of the falloff band, in pixels.
const MIN_BAND: f32 = 1.0;

/// Returns the coverage (0..=1) at `dist` from the centre of a dab.
pub fn dab_alpha(dist: f32, radius: f32, hardness: f32) -> f32 {
    if dist.is_nan() || dist >= radius {
        return 0.0;
    }
    let inner = core_radius(radius, hardness);
    if dist <= inner {
        return 1.0;
    }
    let t = (dist - inner) / (radius - inner);
    1.0 - t * t * (3.0 - 2.0 * t)
}

/// Returns the radius of the fully covered core, leaving a band of at least 1 px.
fn core_radius(radius: f32, hardness: f32) -> f32 {
    let wanted = radius * hardness.clamp(0.0, 1.0);
    wanted.min(radius - MIN_BAND).max(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The centre is fully covered.
    #[test]
    fn centre_is_one() {
        assert_eq!(dab_alpha(0.0, 5.0, 0.5), 1.0);
        assert_eq!(dab_alpha(0.0, 0.5, 1.0), 1.0);
    }

    /// Beyond the radius nothing is covered.
    #[test]
    fn beyond_radius_is_zero() {
        assert_eq!(dab_alpha(5.0, 5.0, 0.5), 0.0);
        assert_eq!(dab_alpha(9.0, 5.0, 0.5), 0.0);
        assert_eq!(dab_alpha(0.0, 0.0, 0.5), 0.0);
    }

    /// Coverage never increases with the distance.
    #[test]
    fn decreases_monotonically() {
        let samples: Vec<f32> = (0..=100)
            .map(|i| dab_alpha(i as f32 * 0.06, 5.0, 0.3))
            .collect();
        assert!(samples.windows(2).all(|w| w[1] <= w[0]));
    }

    /// Even at hardness 1 the edge has partial coverage.
    #[test]
    fn full_hardness_keeps_partial_edge() {
        let a = dab_alpha(4.5, 5.0, 1.0);
        assert!(a > 0.0 && a < 1.0);
    }

    /// NaN distance covers nothing.
    #[test]
    fn nan_distance_is_zero() {
        assert_eq!(dab_alpha(f32::NAN, 5.0, 0.5), 0.0);
    }
}
