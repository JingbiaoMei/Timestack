//! Combining aligned frames: the clipped means that remove satellites, planes and hot pixels (and,
//! from photos of a busy place, the people passing through), and the frames' noise they clip by.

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

/// [`median_clipped_mean`] of whole 8-bit levels, in 8-bit levels, and quicker: bytes sort faster
/// than floats, and from 48 values up they are counted instead. `noise` is in 8-bit levels too, and
/// the spread is never taken below 1 level.
pub fn median_clipped_mean_u8(values: &mut [u8], kappa: f32, noise: impl Fn(f32) -> f32) -> f32 {
    let n = values.len();
    if n == 0 {
        return 0.0;
    }
    if n <= 2 {
        return values.iter().map(|&v| v as f32).sum::<f32>() / n as f32;
    }
    if n < 48 {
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
        let mut counts = [0u16; 256];
        values.iter().for_each(|&v| counts[v as usize] += 1);
        let mut at = 0;
        for (v, &c) in counts.iter().enumerate() {
            values[at..at + c as usize].fill(v as u8);
            at += c as usize;
        }
    }
    let mid = n / 2;
    let median = if n % 2 == 1 { values[mid] as f32 } else { (values[mid - 1] as f32 + values[mid] as f32) / 2.0 };
    let (mut below, mut above) = (mid as isize - 1, mid);
    let mut mad = 0.0;
    for _ in 0..=mid {
        let down = if below >= 0 { median - values[below as usize] as f32 } else { f32::INFINITY };
        let up = if above < n { values[above] as f32 - median } else { f32::INFINITY };
        if down <= up {
            mad = down;
            below -= 1;
        } else {
            mad = up;
            above += 1;
        }
    }
    let limit = kappa * (1.4826 * mad).max(noise(median)).max(1.0);
    let lo = values.partition_point(|&v| (v as f32) < median - limit);
    let hi = values.partition_point(|&v| (v as f32) <= median + limit);
    if hi <= lo { median } else { values[lo..hi].iter().map(|&v| v as u32).sum::<u32>() as f32 / (hi - lo) as f32 }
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

/// How noisy one frame is by brightness, per colour: variance = `slope` x level + `offset` (shot
/// noise grows with the light, read noise does not). Levels are 16-bit (0 to 65535).
#[derive(Clone, Copy, Debug)]
pub struct Noise {
    slope: [f32; 3],
    offset: [f32; 3],
}

impl Noise {
    /// Too little to go on: a standard deviation of 1 everywhere.
    const UNKNOWN: Noise = Noise { slope: [0.0; 3], offset: [1.0; 3] };

    /// As plain numbers, to hand to another worker: the slopes, then the offsets.
    pub fn to_array(&self) -> [f32; 6] {
        let ([a, b, c], [d, e, f]) = (self.slope, self.offset);
        [a, b, c, d, e, f]
    }

    pub fn from_array([a, b, c, d, e, f]: [f32; 6]) -> Noise {
        Noise { slope: [a, b, c], offset: [d, e, f] }
    }

    pub(crate) fn sd(&self, c: usize, level: f32) -> f32 {
        (self.slope[c] * level.max(0.0) + self.offset[c]).max(1.0).sqrt()
    }

    /// Measured on a strip of `pixels` RGB pixels from the difference between two frames at every
    /// few pixels: binned by brightness, each bin's spread taken from its median absolute difference
    /// (so satellites, stars that moved and people walking past barely count), and a line fitted to
    /// the bins. A frame's `Option<&[bool]>` marks the pixels it has (all if `None`). Samples are
    /// multiplied by `scale` first: 1 for 16-bit frames, 257 for 8-bit ones (whole levels).
    pub(crate) fn measure<T: Copy + Into<f32> + Sync>(frames: &[(&[T], Option<&[bool]>)], pixels: usize, scale: f32) -> Noise {
        const STEP: usize = 5;
        const BINS: usize = 128;
        const ENOUGH: usize = 64;
        if frames.len() < 2 {
            return Noise::UNKNOWN;
        }
        let fits: Vec<(f32, f32)> = (0..3)
            .into_par_iter()
            .map(|c| {
                let mut bins: Vec<Vec<f32>> = vec![Vec::new(); BINS];
                let mut level_sums = [0f64; BINS];
                for p in (0..pixels).step_by(STEP) {
                    let mut two = frames.iter().filter(|(_, have)| have.is_none_or(|h| h[p])).map(|(v, _)| v[p * 3 + c].into() * scale);
                    let (Some(a), Some(b)) = (two.next(), two.next()) else { continue };
                    let level = (a + b) / 2.0;
                    // Bins on the square root of the level, as wide as the noise there grows. Whole
                    // 8-bit levels go in bins 4 levels wide instead: in a narrower bin the two values
                    // would often have an even sum, and so only even differences.
                    let bin = if scale > 1.0 { (level / scale * 0.25) as usize } else { (level.sqrt() * 0.5) as usize }.min(BINS - 1);
                    bins[bin].push((a - b).abs());
                    level_sums[bin] += level as f64;
                }
                variance_line(bins.iter_mut().enumerate().filter(|(_, diffs)| diffs.len() >= ENOUGH).map(|(bin, diffs)| {
                    let mid = diffs.len() / 2;
                    let median = *diffs.select_nth_unstable_by(mid, f32::total_cmp).1 as f64;
                    // The difference of two frames has twice one frame's variance.
                    ((level_sums[bin] / diffs.len() as f64), (1.4826 * median).powi(2) / 2.0, diffs.len())
                }))
            })
            .collect();
        Noise { slope: std::array::from_fn(|c| fits[c].0), offset: std::array::from_fn(|c| fits[c].1) }
    }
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
    fn median_clipping_of_bytes_matches_floats() {
        let mut seed = 7u64;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for n in [1, 2, 3, 4, 7, 24, 47, 48, 49, 120, 256] {
            for _ in 0..200 {
                // A background with noise and some passers-by far from it.
                let base = (next() % 200) as u8 + 20;
                let bytes: Vec<u8> = (0..n).map(|_| if next() % 3 == 0 { (next() % 256) as u8 } else { base.saturating_add((next() % 5) as u8) }).collect();
                let noise = 0.5 + (next() % 4) as f32;
                let mut floats: Vec<f32> = bytes.iter().map(|&v| v as f32 * 257.0).collect();
                // The same, with the same least spread of 1 level.
                let want = median_clipped_mean(&mut floats, 3.0, |_| noise.max(1.0) * 257.0) / 257.0;
                let got = median_clipped_mean_u8(&mut bytes.clone(), 3.0, |_| noise);
                assert!((got - want).abs() < 1e-3, "{n} values {bytes:?}: {got} against {want}");
            }
        }
        assert_eq!(median_clipped_mean_u8(&mut [], 3.0, |_| 1.0), 0.0);
    }

    #[test]
    fn noise_of_whole_8_bit_levels_is_measured() {
        // Uniform noise of -3 to 3 levels (a standard deviation of 2) on whole levels, from splitmix64.
        let mut seed = 99u64;
        let mut noise = move || {
            seed = seed.wrapping_add(0x9e3779b97f4a7c15);
            let mut z = seed;
            z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
            ((z ^ (z >> 31)) % 7) as f64 - 3.0
        };
        let n = 100_000;
        let scene: Vec<f64> = (0..n * 3).map(|i| 30.0 + ((i / 3 * 7) % 190) as f64).collect();
        let a: Vec<u8> = scene.iter().map(|&v| (v + noise()) as u8).collect();
        let b: Vec<u8> = scene.iter().map(|&v| (v + noise()) as u8).collect();
        let m = Noise::measure(&[(a.as_slice(), None), (b.as_slice(), None)], n, 257.0);
        for c in 0..3 {
            for level in [40.0, 120.0, 200.0] {
                let sd = m.sd(c, level * 257.0) / 257.0;
                assert!((sd - 2.0).abs() < 0.2, "colour {c} at {level}: {sd:.2} levels ({m:?})");
            }
        }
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
