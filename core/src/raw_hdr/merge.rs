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

/// One output row. Clipping is censored data: both readings are compared at the lower ceiling.
/// A significant difference in any colour selects the reference for the entire pixel.
pub(super) fn row(out: &mut [f32], y: usize, frame_rows: &[(&Frame, &[u16])], wb: [f32; 3]) {
    let (first, reference) = frame_rows[0];
    for (x, pixel) in out.as_chunks_mut::<3>().0.iter_mut().enumerate() {
        let i = x * 3;
        let base: [f32; 3] = std::array::from_fn(|c| reference[i + c] as f32);
        let mut total = [0.0; 3];
        let mut weight = [0.0; 3];
        let mut shortest = 1.0;
        let mut fallback = base;
        let mut moved = false;
        for &(f, samples) in frame_rows {
            if !f.inside[y].contains(&x) {
                continue;
            }
            let scale = f.exposure.recip();
            let ceiling = CLIP * scale.min(1.0);
            let px = &samples[i..i + 3];
            if f.exposure < shortest {
                shortest = f.exposure;
                fallback = std::array::from_fn(|c| px[c] as f32 * scale);
            }
            for c in 0..3 {
                let v = px[c] as f32;
                let light = v * scale;
                let variance = f.variance(c, base[c]);
                let delta = light.min(ceiling) - base[c].min(ceiling);
                // Allow small registration errors at edges and variation in shutter timing.
                let tolerance = 0.14 * base[c].min(ceiling);
                if delta * delta > 36.0 * (variance + first.variance(c, base[c])) + tolerance * tolerance {
                    moved = true;
                    break;
                }
                let t = ((CLIP - v) / (0.16 * WHITE)).clamp(0.0, 1.0);
                let w = f.sharp * t * t * (3.0 - 2.0 * t) / variance;
                total[c] += light * w;
                weight[c] += w;
            }
            if moved {
                break;
            }
        }
        *pixel = if moved { base } else {
            std::array::from_fn(|c| if weight[c] > 0.0 { total[c] / weight[c] } else { fallback[c] })
        };
        // At the last available exposure there may be no measurement left for a
        // channel. White balance would turn a blown sun magenta. Fade those nearly
        // white highlights to the camera neutral, leaving saturated colours alone.
        let limit = if moved { WHITE } else { WHITE / shortest };
        let peak = pixel[0].max(pixel[1]).max(pixel[2]);
        if peak > 0.94 * limit && frame_rows.len() > 1 {
            let balanced: [f32; 3] = std::array::from_fn(|c| pixel[c] * wb[c]);
            let high = balanced[0].max(balanced[1]).max(balanced[2]);
            let low = balanced[0].min(balanced[1]).min(balanced[2]);
            let fade = ((peak / limit - 0.94) / 0.035).min(1.0) * ((low / high - 0.2) / 0.2).clamp(0.0, 1.0);
            let white = high.min(limit * wb[0].min(wb[1]).min(wb[2]));
            for c in 0..3 {
                pixel[c] += fade * (white / wb[c] - pixel[c]);
            }
        }
    }
}
