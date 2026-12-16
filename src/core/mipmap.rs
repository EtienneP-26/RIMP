//! Mip chain generation for premultiplied RGBA8 tile regions.

/// Builds levels 1..=N of the mip chain (each half size) down to 1x1.
///
/// `rgba` holds `w * h * 4` premultiplied bytes; `w` and `h` must be powers
/// of two. Returns an empty chain if the input is invalid.
pub fn build_mip_chain(rgba: &[u8], w: usize, h: usize) -> Vec<Vec<u8>> {
    let valid = w.is_power_of_two() && h.is_power_of_two() && rgba.len() == w * h * 4;
    if !valid {
        return Vec::new();
    }
    let mut chain: Vec<Vec<u8>> = Vec::new();
    let (mut cw, mut ch) = (w, h);
    while cw > 1 || ch > 1 {
        let next = downsample(chain.last().map_or(rgba, |v| v.as_slice()), cw, ch);
        cw = (cw / 2).max(1);
        ch = (ch / 2).max(1);
        chain.push(next);
    }
    chain
}

/// Halves a region (each axis at most down to 1) with a rounded 2x2 box average.
fn downsample(src: &[u8], w: usize, h: usize) -> Vec<u8> {
    let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
    let mut out = Vec::with_capacity(nw * nh * 4);
    for y in 0..nh {
        for x in 0..nw {
            let (x0, y0) = (x * 2, y * 2);
            let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
            for c in 0..4 {
                let at = |px: usize, py: usize| u32::from(src[(py * w + px) * 4 + c]);
                let sum = at(x0, y0) + at(x1, y0) + at(x0, y1) + at(x1, y1);
                out.push(((sum + 2) / 4) as u8);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uniform_colour_stays_same() {
        let src = [10u8, 20, 30, 40].repeat(64 * 64);
        for level in build_mip_chain(&src, 64, 64) {
            assert!(level.chunks(4).all(|p| p == [10, 20, 30, 40]));
        }
    }

    #[test]
    fn two_by_two_averages_with_rounding() {
        let src = [0, 0, 0, 0, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1];
        assert_eq!(build_mip_chain(&src, 2, 2), vec![vec![1, 1, 1, 1]]);
        let src = [0, 0, 0, 0, 0, 0, 0, 0, 2, 4, 6, 8, 0, 0, 0, 0];
        assert_eq!(build_mip_chain(&src, 2, 2), vec![vec![1, 1, 2, 2]]);
    }

    #[test]
    fn level_count_and_sizes_for_64() {
        let chain = build_mip_chain(&vec![0u8; 64 * 64 * 4], 64, 64);
        let sizes: Vec<usize> = chain.iter().map(|l| l.len() / 4).collect();
        assert_eq!(sizes, vec![1024, 256, 64, 16, 4, 1]);
    }

    #[test]
    fn invalid_input_gives_empty_chain() {
        assert!(build_mip_chain(&[0; 12], 3, 1).is_empty());
        assert!(build_mip_chain(&[0; 4], 2, 2).is_empty());
    }
}
