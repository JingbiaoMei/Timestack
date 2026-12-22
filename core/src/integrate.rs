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

pub(crate) fn clipped_mean(values: &[f32], kappa: f32, passes: u32) -> f32 {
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

/// Mean of the values within `kappa` robust standard deviations of their median, the deviation
/// taken from the median absolute deviation (times 1.4826) but never below `noise`. Unlike the
/// kappa-sigma clipping above, one satellite among a handful of frames cannot widen the spread
/// enough to hide itself: with N values, a lone outlier lies at most (N - 1) / sqrt(N) standard
/// deviations from the plain mean, which never reaches 2.5 for 7 frames or fewer.
///
/// `noise` gives the standard deviation the frames' noise alone has at a brightness. A spread
/// measured from a handful of values is often far smaller than that and would reject good values
/// (a quarter of the frames' worth with 3 frames); with `noise` as its floor, about 1 good value in
/// 300 is lost at kappa 3. `values` is used as scratch.
pub fn median_clipped_mean(values: &mut [f32], kappa: f32, noise: impl Fn(f32) -> f32) -> f32 {
    let n = values.len();
    if n == 0 {
        return 0.0;
    }
    if n <= 2 {
        return values.iter().sum::<f32>() / n as f32;
    }
    // A stack has few frames, and insertion sort is the quickest way to order a few values.
    if n <= 32 {
        for i in 1..n {
            let v = values[i];
            let mut j = i;
            while j > 0 && values[j - 1] > v {
                values[j] = values[j - 1];
                j -= 1;
            }
            values[j] = v;
        }
    } else {
        values.sort_unstable_by(f32::total_cmp);
    }
    let mid = n / 2;
    let median = if n % 2 == 1 { values[mid] } else { (values[mid - 1] + values[mid]) / 2.0 };
    // The median distance from the median: distances grow outwards on both sides of it in the
    // sorted values, so walking out from the middle meets them in order.
    let (mut below, mut above) = (mid as isize - 1, mid);
    let mut mad = 0.0;
    for _ in 0..=mid {
        let down = if below >= 0 { median - values[below as usize] } else { f32::INFINITY };
        let up = if above < n { values[above] - median } else { f32::INFINITY };
        if down <= up {
            mad = down;
            below -= 1;
        } else {
            mad = up;
            above += 1;
        }
    }
    let limit = kappa * (1.4826 * mad).max(noise(median)).max(1.0);
    // The values kept are a run of the sorted values.
    let lo = values.partition_point(|&v| v < median - limit);
    let hi = values.partition_point(|&v| v <= median + limit);
    if hi <= lo { median } else { values[lo..hi].iter().sum::<f32>() / (hi - lo) as f32 }
}

/// Mean of a pixel's values across frames without its outliers (satellites, planes, hot pixels),
/// for any number of frames.
///
/// From 7 values up, the brightest and faintest values are tested one at a time against the mean
/// and standard deviation of the others (leave one out, so an outlier cannot hide by widening the
/// spread), rejecting up to a quarter of the values; this is a few passes over the values. Fewer
/// values than that give too rough a standard deviation, so [`median_clipped_mean`] is used.
/// Either way the standard deviation is never taken below `noise`, the frames' own noise by
/// brightness (see [`median_clipped_mean`]). `values` is used as scratch.
pub fn robust_mean(values: &mut [f32], kappa: f32, noise: impl Fn(f32) -> f32) -> f32 {
    let n = values.len();
    if n < 7 {
        return median_clipped_mean(values, kappa, noise);
    }
    let mut len = n;
    for _ in 0..n / 4 {
        let kept = &values[..len];
        let (mut sum, mut lo, mut hi) = (0f64, 0usize, 0usize);
        for (i, &v) in kept.iter().enumerate() {
            sum += v as f64;
            if v < kept[lo] {
                lo = i;
            }
            if v > kept[hi] {
                hi = i;
            }
        }
        let mean = sum / len as f64;
        let squares: f64 = kept.iter().map(|&v| (v as f64 - mean).powi(2)).sum();
        // Mean and standard deviation of the others, leaving out the value at `i`.
        let without = |i: usize| {
            let v = kept[i] as f64;
            let m = (sum - v) / (len - 1) as f64;
            let ss = squares - (v - mean).powi(2) - (len - 1) as f64 * (m - mean).powi(2);
            (m, (ss.max(0.0) / (len - 2) as f64).sqrt().max(noise(m as f32) as f64).max(1.0))
        };
        let (m_hi, sd_hi) = without(hi);
        let (m_lo, sd_lo) = without(lo);
        let reject = if kept[hi] as f64 - m_hi > kappa as f64 * sd_hi {
            hi
        } else if m_lo - kept[lo] as f64 > kappa as f64 * sd_lo {
            lo
        } else {
            // Nothing (more) to reject: the usual case, and the mean is already known.
            return mean as f32;
        };
        values.swap(reject, len - 1);
        len -= 1;
    }
    (values[..len].iter().map(|&v| v as f64).sum::<f64>() / len as f64) as f32
}

/// A line through measured noise: variance = slope x level + offset (shot noise grows with the
/// light, read noise does not), from `(level, variance, count)` per brightness bin. Weighted least
/// squares, where a bin's variance is as uncertain as its square over its count. Returns
/// `(slope, offset)`: a line through zero if the offset comes out below zero, a flat line if the
/// slope does; with no bins, a variance of 1.
pub(crate) fn variance_line(bins: impl IntoIterator<Item = (f64, f64, usize)>) -> (f32, f32) {
    let (mut sw, mut sx, mut sy, mut sxx, mut sxy) = (0f64, 0f64, 0f64, 0f64, 0f64);
    for (level, variance, count) in bins {
        let w = count as f64 / variance.max(1.0).powi(2);
        (sw, sx, sy, sxx, sxy) = (sw + w, sx + w * level, sy + w * variance, sxx + w * level * level, sxy + w * level * variance);
    }
    if sw == 0.0 {
        return (0.0, 1.0);
    }
    let det = sw * sxx - sx * sx;
    let (mut slope, mut offset) = if det > 1e-9 * sw * sxx { ((sw * sxy - sx * sy) / det, (sxx * sy - sx * sxy) / det) } else { (0.0, sy / sw) };
    if offset < 0.0 {
        (slope, offset) = (if sxx > 0.0 { sxy / sxx } else { 0.0 }, 0.0);
    }
    if slope < 0.0 {
        (slope, offset) = (0.0, sy / sw);
    }
    (slope as f32, offset as f32)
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
    fn median_clipping_drops_a_lone_satellite_in_few_frames() {
        let mut values = [1000.0, 1010.0, 990.0, 1005.0, 995.0, 1002.0, 40000.0];
        // Plain kappa-sigma clipping cannot reject it: 7 values, kappa 2.5.
        assert!(clipped_mean(&values, 2.5, 3) > 6000.0);
        let m = median_clipped_mean(&mut values, 3.0, |_| 1.0);
        assert!((m - 1000.3).abs() < 1.0, "got {m}");
        let mut two = [100.0, 300.0];
        assert_eq!(median_clipped_mean(&mut two, 3.0, |_| 1.0), 200.0);
        let mut same = [7.0; 6];
        assert_eq!(median_clipped_mean(&mut same, 3.0, |_| 1.0), 7.0);
        let mut even = [10.0, 12.0, 11.0, 13.0, 9.0, 500.0];
        assert!((median_clipped_mean(&mut even, 3.0, |_| 1.0) - 11.0).abs() < 1e-4);
    }

    #[test]
    fn robust_mean_drops_outliers_at_any_count() {
        // 7 values: one satellite.
        let mut seven = [1000.0, 1010.0, 990.0, 1005.0, 995.0, 1002.0, 40000.0];
        assert!((robust_mean(&mut seven, 3.0, |_| 1.0) - 1000.33).abs() < 0.1);
        // 20 values with noise, a plane and a dark dropout.
        let mut twenty: Vec<f32> = (0..20).map(|i| 2000.0 + ((i * 37) % 11) as f32 * 4.0 - 20.0).collect();
        let clean = twenty.iter().sum::<f32>() / 20.0;
        let mut dirty = twenty.clone();
        dirty[3] = 30000.0;
        dirty[11] = 100.0;
        let kept_mean = (clean * 20.0 - twenty[3] - twenty[11]) / 18.0;
        assert!((robust_mean(&mut dirty, 3.0, |_| 1.0) - kept_mean).abs() < 0.01);
        // Nothing to reject: the plain mean.
        assert!((robust_mean(&mut twenty, 3.0, |_| 1.0) - clean).abs() < 0.01);
        // Fewer than 7 goes through the median.
        let mut five = [10.0, 11.0, 9.0, 10.0, 900.0];
        assert!((robust_mean(&mut five, 3.0, |_| 1.0) - 10.0).abs() < 1e-4);
        let mut flat = [42.0f32; 30];
        assert_eq!(robust_mean(&mut flat, 3.0, |_| 1.0), 42.0);
    }

    #[test]
    fn the_noise_floor_keeps_good_values_and_still_drops_satellites() {
        // Three frames, noise 30: 1060 is two standard deviations out, but the three values alone
        // look far tighter than that.
        let mut values = [1000.0, 1003.0, 1060.0];
        assert!((median_clipped_mean(&mut values, 3.0, |_| 1.0) - 1001.5).abs() < 1e-3);
        let mut values = [1000.0, 1003.0, 1060.0];
        assert!((median_clipped_mean(&mut values, 3.0, |_| 30.0) - 1021.0).abs() < 1e-3);
        let mut values = [1000.0, 1003.0, 9000.0];
        assert!((median_clipped_mean(&mut values, 3.0, |_| 30.0) - 1001.5).abs() < 1e-3);
        // The floor is asked for at the pixel's brightness.
        let mut values = [1000.0, 1003.0, 1060.0];
        assert!((median_clipped_mean(&mut values, 3.0, |level| if level > 900.0 { 30.0 } else { 1.0 }) - 1021.0).abs() < 1e-3);
        // Leave one out, from 7 values: the same.
        let mut seven = [1000.0, 1003.0, 997.0, 1001.0, 999.0, 1002.0, 1075.0];
        assert!((robust_mean(&mut seven, 3.0, |_| 30.0) - 1011.0).abs() < 1e-3);
        let mut seven = [1000.0, 1003.0, 997.0, 1001.0, 999.0, 1002.0, 9000.0];
        assert!((robust_mean(&mut seven, 3.0, |_| 30.0) - 1000.333).abs() < 1e-2);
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
