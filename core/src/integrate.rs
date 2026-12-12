//! Combining aligned frames: the sigma-clipped mean that removes satellites, planes and hot pixels.

use rayon::prelude::*;

/// Most frames one call can combine.
pub const MAX_FRAMES: usize = 256;

/// Kappa-sigma clipped mean per sample across `frames` (all the same length).
///
/// Each pass drops the values further than `kappa` standard deviations from the mean of the values
/// kept by the pass before; `passes` clipping passes follow the first, unclipped one.
pub fn sigma_clip_mean(frames: &[&[u16]], kappa: f32, passes: u32, out: &mut [f32]) {
    let k = frames.len();
    assert!((1..=MAX_FRAMES).contains(&k), "1 to {MAX_FRAMES} frames");
    assert!(frames.iter().all(|f| f.len() == out.len()), "frame size differs");
    const CHUNK: usize = 4096;
    out.par_chunks_mut(CHUNK).enumerate().for_each(|(ci, chunk)| {
        let mut values = [0f32; MAX_FRAMES];
        for (j, o) in chunk.iter_mut().enumerate() {
            let i = ci * CHUNK + j;
            for (v, f) in values.iter_mut().zip(frames) {
                *v = f[i] as f32;
            }
            *o = clipped_mean(&values[..k], kappa, passes);
        }
    });
}

fn clipped_mean(values: &[f32], kappa: f32, passes: u32) -> f32 {
    let (mut lo, mut hi) = (f32::MIN, f32::MAX);
    let mut mean = 0.0;
    for _ in 0..=passes {
        let (mut sum, mut n) = (0f32, 0u32);
        for &v in values {
            if v >= lo && v <= hi {
                sum += v;
                n += 1;
            }
        }
        if n == 0 {
            break;
        }
        mean = sum / n as f32;
        let mut dev = 0f32;
        for &v in values {
            if v >= lo && v <= hi {
                dev += (v - mean) * (v - mean);
            }
        }
        let sd = (dev / n as f32).sqrt();
        if sd == 0.0 {
            break;
        }
        (lo, hi) = (mean - kappa * sd, mean + kappa * sd);
    }
    mean
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outlier_is_rejected() {
        let mut frames: Vec<Vec<u16>> = (0..19).map(|i| vec![1000 + (i % 3) as u16 * 10]).collect();
        frames.push(vec![60000]); // a satellite
        let refs: Vec<&[u16]> = frames.iter().map(|f| f.as_slice()).collect();
        let mut out = [0f32];
        sigma_clip_mean(&refs, 2.5, 2, &mut out);
        assert!((out[0] - 1009.5).abs() < 2.0, "got {}", out[0]);
    }

    #[test]
    fn no_passes_is_a_plain_mean() {
        let frames = [vec![10u16, 0], vec![20, 0], vec![90, 6]];
        let refs: Vec<&[u16]> = frames.iter().map(|f| f.as_slice()).collect();
        let mut out = [0f32; 2];
        sigma_clip_mean(&refs, 1.0, 0, &mut out);
        assert_eq!(out, [40.0, 2.0]);
    }

    #[test]
    fn identical_values_stay() {
        let frames = vec![vec![7u16; 5000]; 4];
        let refs: Vec<&[u16]> = frames.iter().map(|f| f.as_slice()).collect();
        let mut out = vec![0f32; 5000];
        sigma_clip_mean(&refs, 2.0, 3, &mut out);
        assert!(out.iter().all(|&v| v == 7.0));
    }
}
