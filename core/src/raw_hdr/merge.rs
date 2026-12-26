//! Exposure and noise are measured before combining. All levels here are in 16-bit sensor units.

use rayon::prelude::*;

use crate::image::Rgb;
use crate::integrate::variance_line;

pub(super) const WHITE: f32 = 65535.0;
const CLIP: f32 = WHITE * 0.975;

/// A sparse grid of green samples in the reference coordinates. The median rejects changes in
/// the scene, and discarding both ends keeps black subtraction and saturation out of the ratio.
pub(super) fn samples(image: &Rgb<u16>, inside: &[std::ops::Range<usize>]) -> Vec<u16> {
    let step = image.width.max(image.height).div_ceil(480);
    (0..image.height).step_by(step).flat_map(|y| {
        (0..image.width).step_by(step).map(move |x| if inside[y].contains(&x) { image.row(y)[3 * x + 1] } else { 0 })
    }).collect()
}

pub(super) fn exposure(first: &[u16], other: &[u16], stops: Option<f64>) -> f32 {
    let mut ratios: Vec<f32> = first.iter().zip(other).filter_map(|(&a, &b)| {
        (a.min(b) >= 500 && a.max(b) < 55000).then(|| b as f32 / a as f32)
    }).collect();
    let half = ratios.len() / 2;
    let measured = (ratios.len() >= (first.len() / 200).max(32)).then(|| *ratios.select_nth_unstable_by(half, f32::total_cmp).1);
    let ratio = match (stops, measured) {
        (Some(ev), value) => {
            let nominal = 2f32.powf(ev as f32);
            // Correct rounded shutter times. A large disagreement can instead be moving subjects.
            value.filter(|v| (0.67..1.5).contains(&(v / nominal))).unwrap_or(nominal)
        }
        (None, value) => value.unwrap_or(1.0),
    };
    ratio.clamp(1.0 / 1024.0, 1024.0)
}

/// Shot and read variance per channel. A second difference two pixels apart compares like
/// Bayer sites and cancels linear gradients. Its variance is six times the noise variance.
/// Use robust spreads in brightness bins, before any interpolation for camera movement.
pub(super) fn noise(image: &Rgb<u16>) -> [(f32, f32); 3] {
    let mut fits = [(0.0, 0.0); 3];
    fits.par_iter_mut().enumerate().for_each(|(c, fit)| {
        let mut bins = vec![Vec::new(); 128];
        let mut sums = [0.0f64; 128];
        let step = (image.width.max(image.height) / 800) | 1;
        for y in (0..image.height).step_by(step) {
            let row = image.row(y);
            for x in (2..image.width.saturating_sub(2)).step_by(step) {
                let i = x * 3 + c;
                let (a, b, d) = (row[i - 6] as f32, row[i] as f32, row[i + 6] as f32);
                let level = (a + b + d) / 3.0;
                if level < 64.0 || level > 56000.0 {
                    continue;
                }
                let bin = (level.sqrt() * 0.5) as usize;
                sums[bin] += level as f64;
                bins[bin].push((a + d - 2.0 * b).abs());
            }
        }
        let (shot, read) = variance_line(bins.iter_mut().enumerate().filter(|(_, b)| b.len() >= 48).map(|(i, b)| {
            let n = b.len();
            let mad = *b.select_nth_unstable_by(n / 2, f32::total_cmp).1 as f64;
            (sums[i] / n as f64, (1.4826 * mad).powi(2) / 6.0, n)
        }));
        // Textured scenes overestimate the noise. Bound the fit, including for very small photos.
        *fit = (shot.clamp(0.1, 64.0), read.clamp(16.0, 40000.0));
    });
    fits
}

pub(super) struct Frame {
    pub exposure: f32,
    pub noise: [(f32, f32); 3],
    pub inside: Vec<std::ops::Range<usize>>,
    pub sharp: f32,
}

impl Frame {
    /// Equal light has the same expected value in all frames, so use the reference estimate
    /// for the shot term. Weighting individual noisy readings by their inverse biases dark.
    fn variance(&self, c: usize, level: f32) -> f32 {
        let (shot, read) = self.noise[c];
        (shot * level * self.exposure + read) / (self.exposure * self.exposure)
    }
}

/// One pixel for registration error, two for motion support and one to
/// check the choice of exposure on either side of the handover.
pub(super) const BORDER: usize = 4;

fn ramp(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A residual on a slope can be a fraction of a pixel of registration error. Compare
/// the reference with the range within one pixel in the other frame before voting.
/// In both comparisons the lower clipping ceiling is the last observable value.
fn motion(frames: &[Frame], strips: &[Vec<u16>], w: usize, top: usize) -> Vec<u8> {
    let h = strips[0].len() / (w * 3);
    let mut votes = vec![0u8; w * h];
    votes.par_chunks_mut(w).with_min_len(8).enumerate().for_each(|(y, row)| {
        let first = &frames[0];
        let reference = &strips[0][y * w * 3..];
        for (f, data) in frames[1..].iter().zip(&strips[1..]) {
            let scale = f.exposure.recip();
            let ceiling = CLIP * scale.min(1.0);
            let inside = &f.inside[top + y];
            for x in inside.clone() {
                if row[x] != 0 { continue; }
                for c in 0..3 {
                    let i = x * 3 + c;
                    let level = reference[i] as f32;
                    let target = level.min(ceiling);
                    let other = (data[y * w * 3 + i] as f32 * scale).min(ceiling);
                    let delta = other - target;
                    let tolerance = 0.14 * target;
                    let limit = 36.0 * (f.variance(c, level) + first.variance(c, level)) + tolerance * tolerance;
                    if delta * delta <= limit { continue; }
                    let mut lo = other;
                    let mut hi = other;
                    for yy in y.saturating_sub(1)..=(y + 1).min(h - 1) {
                        let range = &f.inside[top + yy];
                        for xx in x.saturating_sub(1).max(range.start)..(x + 2).min(range.end) {
                            let v = (data[(yy * w + xx) * 3 + c] as f32 * scale).min(ceiling);
                            lo = lo.min(v);
                            hi = hi.max(v);
                        }
                    }
                    let d = target - target.clamp(lo, hi);
                    if d * d > limit {
                        row[x] = 1;
                        break;
                    }
                }
            }
        }
    });
    let mut horizontal = vec![0u8; w * h];
    horizontal.par_chunks_mut(w).zip(votes.par_chunks(w)).for_each(|(out, row)| {
        for (x, v) in out.iter_mut().enumerate() {
            *v = row[x.saturating_sub(2)..(x + 3).min(w)].iter().sum();
        }
    });
    votes.par_chunks_mut(w).with_min_len(8).enumerate().for_each(|(y, row)| {
        row.fill(0);
        for yy in y.saturating_sub(2)..=(y + 2).min(h - 1) {
            for (dst, src) in row.iter_mut().zip(&horizontal[yy * w..]) { *dst += src; }
        }
    });
    votes
}

/// A clipped site also spoils the demosaiced colours around it. Give the exposure
/// less weight throughout the support of the demosaic, including on the dark side.
fn peaks(data: &[u16], w: usize) -> Vec<u16> {
    let mut horizontal = vec![0u16; data.len() / 3];
    horizontal.par_chunks_mut(w).zip(data.par_chunks(w * 3)).with_min_len(8).for_each_init(
        || vec![0u16; w + 4],
        |line, (out, row)| {
            for (p, rgb) in line[2..].iter_mut().zip(row.chunks_exact(3)) {
                *p = rgb[0].max(rgb[1]).max(rgb[2]);
            }
            for (p, window) in out.iter_mut().zip(line.windows(5)) {
                *p = window[0].max(window[1]).max(window[2]).max(window[3]).max(window[4]);
            }
        },
    );
    let h = horizontal.len() / w;
    let mut out = vec![0u16; w * h];
    out.par_chunks_mut(w).with_min_len(8).enumerate().for_each(|(y, row)| {
        for yy in y.saturating_sub(2)..=(y + 2).min(h - 1) {
            for (dst, &src) in row.iter_mut().zip(&horizontal[yy * w..]) { *dst = (*dst).max(src); }
        }
    });
    out
}

pub(super) fn strip(
    out: &mut [f32], w: usize, frames: &[Frame], strips: &[Vec<u16>], top: usize, y0: usize, wb: [f32; 3],
) {
    let votes = motion(frames, strips, w, top);
    let maxima: Vec<_> = strips.par_iter().map(|s| peaks(s, w)).collect();
    let h = strips[0].len() / (w * 3);
    let first = (y0 - top).saturating_sub(1);
    let last = (y0 - top + out.len() / (w * 3) + 1).min(h);
    let mut scene = vec![0.0; (last - first) * w * 3];
    scene.par_chunks_mut(w * 3).with_min_len(4).enumerate().for_each(|(y, dst)| {
        let k = (first + y) * w;
        let inputs: Vec<_> = frames.iter().zip(strips).zip(&maxima)
            .map(|((f, s), m)| (f, &s[k * 3..(k + w) * 3], &m[k..k + w])).collect();
        let clear_channel = |index: usize, x: usize, c: usize| {
            let frame = &frames[index];
            let line = first + y;
            (line.saturating_sub(2)..(line + 3).min(h)).all(|yy| {
                (x.saturating_sub(2)..(x + 3).min(w)).all(|xx| {
                    frame.inside[top + yy].contains(&xx) && (strips[index][(yy * w + xx) * 3 + c] as f32) < CLIP
                })
            })
        };
        row(dst, top + first + y, &inputs, &votes[k..k + w], wb, clear_channel);
    });
    // Along moving twigs even the last usable photo may alternate between
    // sensed and interpolated values. Give the two Bayer phases equal weight
    // only where motion has support and clipping affects the demosaic.
    let row_len = w * 3;
    out.par_chunks_mut(row_len).enumerate().for_each(|(dy, dst)| {
        let y = y0 - top + dy;
        let offset = (y - first) * row_len;
        dst.copy_from_slice(&scene[offset..offset + row_len]);
        if y == 0 || y + 1 == h { return; }
        for x in 1..w.saturating_sub(1) {
            let at = y * w + x;
            if votes[at] <= 6 { continue; }
            if !maxima.iter().any(|m| m[at] as f32 >= CLIP) { continue; }
            let strength = ramp((votes[at] as f32 - 6.0) / 5.0);
            let i = offset + x * 3;
            for c in 0..3 {
                let v = scene[i + c];
                let line = |k: usize| scene[k - 3] + 2.0 * scene[k] + scene[k + 3];
                let mean = (line(i + c - row_len) + 2.0 * line(i + c) + line(i + c + row_len)) / 16.0;
                dst[x * 3 + c] = v + strength * (mean - v);
            }
        }
    });
}

fn row(
    out: &mut [f32], y: usize, inputs: &[(&Frame, &[u16], &[u16])], votes: &[u8], wb: [f32; 3],
    clear_channel: impl Fn(usize, usize, usize) -> bool,
) {
    for (x, pixel) in out.as_chunks_mut::<3>().0.iter_mut().enumerate() {
        let i = x * 3;
        let base: [f32; 3] = std::array::from_fn(|c| inputs[0].1[i + c] as f32);
        let mut total = [0.0; 3];
        let mut weight = [0.0; 3];
        let mut shortest = 1.0;
        let mut fallback = base;
        let mut clear = 0.0;
        let mut single = base;
        for &(f, samples, peaks) in inputs {
            if !f.inside[y].contains(&x) { continue; }
            let scale = f.exposure.recip();
            let px = &samples[i..i + 3];
            let peak = peaks[x] as f32;
            if f.exposure < shortest {
                shortest = f.exposure;
                fallback = std::array::from_fn(|c| px[c] as f32 * scale);
            }
            if peak < CLIP && f.exposure > clear {
                clear = f.exposure;
                single = std::array::from_fn(|c| px[c] as f32 * scale);
            }
            let reliability = ramp((CLIP - peak) / (0.16 * WHITE));
            if reliability == 0.0 { continue; }
            for c in 0..3 {
                let v = px[c] as f32;
                let w = f.sharp * reliability / f.variance(c, base[c]);
                total[c] += v * scale * w;
                weight[c] += w;
            }
        }
        // Prefer the reference instant for moving objects, except where that would
        // discard measured highlight detail. A lone disagreement cannot move a pixel.
        if (inputs[0].2[x] as f32) < CLIP { single = base; }
        if clear > 0.0 {
            let blend = ramp((votes[x] as f32 - 3.0) / 8.0);
            for c in 0..3 {
                let mean = if weight[c] > 0.0 { total[c] / weight[c] } else { single[c] };
                pixel[c] = mean + blend * (single[c] - mean);
            }
        } else {
            // A clear-looking centre among clipped neighbours can just be a
            // demosaic undershoot. Keep the shortest instant together. Rescue
            // a missing channel only if its own full neighbourhood is clear.
            *pixel = fallback;
            for c in 0..3 {
                if fallback[c] * shortest < CLIP { continue; }
                let mut best = 0.0;
                for (index, &(f, samples, _)) in inputs.iter().enumerate() {
                    if f.exposure <= best || !f.inside[y].contains(&x) { continue; }
                    let v = samples[i + c] as f32;
                    if v < CLIP && clear_channel(index, x, c) {
                        best = f.exposure;
                        pixel[c] = v / best;
                    }
                }
            }
        }
        // Only the last usable exposure sets the neutral handover. Never substitute
        // the reference's lower ceiling because something nearby moved.
        let peak = pixel[0].max(pixel[1]).max(pixel[2]) * shortest;
        if inputs.len() == 1 || peak < 0.94 * WHITE { continue; }
        let limit = WHITE / shortest;
        let balanced: [f32; 3] = std::array::from_fn(|c| pixel[c] * wb[c]);
        let high = balanced[0].max(balanced[1]).max(balanced[2]);
        let low = balanced[0].min(balanced[1]).min(balanced[2]);
        let fade = ramp((peak / WHITE - 0.94) / 0.035) * ramp((low / high - 0.2) / 0.2);
        let white = high.min(limit * wb[0].min(wb[1]).min(wb[2]));
        for c in 0..3 {
            pixel[c] += fade * (white / wb[c] - pixel[c]);
        }
    }
}
