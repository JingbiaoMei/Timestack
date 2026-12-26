//! Learn one rendering for the whole bracket. A common tone curve preserves greys,
//! and a correction proportional to R−G and B−G can turn a hue without tinting white.

use super::*;
use crate::decode::decode_jpeg;

const KNOTS: usize = 15;
const TERMS: usize = KNOTS + 6;

pub(super) struct Style {
    // Corrections to the sRGB curve every sixteen levels, with black and white pinned.
    tone: [f32; KNOTS + 2],
    colour: [[f32; 2]; 3],
}

impl Default for Style {
    fn default() -> Self {
        // A modest S curve and a little saturation for cameras without a preview.
        Self {
            tone: [0., -5., -10., -13., -14., -12., -8., -3., 2., 6., 9., 10., 9., 7., 4., 1., 0.],
            colour: [[0.06, -0.01], [-0.02, -0.01], [-0.02, 0.07]],
        }
    }
}

struct Sample {
    rgb: [f32; 3],
    jpeg: [f32; 3],
}

impl Style {
    pub(super) fn camera(photo: &Developed, bytes: &[u8]) -> Option<Self> {
        let jpeg = decode_jpeg(&metadata::raw_jpeg(bytes)?).ok()?;
        let (w, h) = (photo.image.width, photo.image.height);
        let (jw, jh) = (jpeg.width, jpeg.height);
        if w.min(h) < 128 || jw.min(jh) < 128 || ((jw * h) as f32 / (jh * w) as f32 - 1.0).abs() > 0.02 {
            return None;
        }
        let look = Look::camera(photo.white_balance, photo.xyz_to_camera.as_ref(), 1.0);
        // Flat patches tolerate a different crop, lens corrections and JPEG sharpening.
        let step = (w.max(h) / 400).max(4);
        let side = step / 2;
        let mut pairs = Vec::new();
        for y in (0..h - side).step_by(step) {
            for x in (0..w - side).step_by(step) {
                let mut cam = [0.0; 3];
                let mut peak = 0;
                for yy in y..y + side {
                    for p in photo.image.row(yy)[x * 3..(x + side) * 3].chunks_exact(3) {
                        for c in 0..3 {
                            cam[c] += p[c] as f32;
                            peak = peak.max(p[c]);
                        }
                    }
                }
                if peak > 60000 { continue; }
                let rgb = std::array::from_fn(|c| {
                    let v: f32 = (0..3).map(|k| look.matrix[c][k] * cam[k] * look.white_balance[k]).sum();
                    srgb_curve((v / ((side * side) as f32 * WHITE)).clamp(0.0, 1.0)) * 255.0
                });
                let x0 = x * jw / w;
                let x1 = ((x + side) * jw / w).max(x0 + 1);
                let y0 = y * jh / h;
                let y1 = ((y + side) * jh / h).max(y0 + 1);
                let n = ((x1 - x0) * (y1 - y0)) as f32;
                let mut target = [0.0; 3];
                let mut squares = 0.0;
                for yy in y0..y1 {
                    for p in jpeg.row(yy)[x0 * 3..x1 * 3].chunks_exact(3) {
                        for c in 0..3 { target[c] += p[c] as f32; }
                        squares += (p[1] as f32).powi(2);
                    }
                }
                let target = target.map(|v| v / n);
                let luma = |v: [f32; 3]| 0.299 * v[0] + 0.587 * v[1] + 0.114 * v[2];
                if (20.0..240.0).contains(&luma(rgb)) && luma(target) > 12.0
                    && target.iter().all(|&v| v < 248.0) && squares / n - target[1].powi(2) < 100.0
                {
                    pairs.push(Sample { rgb, jpeg: target });
                }
            }
        }
        Self::fit(&pairs)
    }

    /// Robust least squares. Only two adjacent knots and two colour coefficients
    /// enter each observation. Penalise curvature to bridge gaps in the histogram.
    fn fit(samples: &[Sample]) -> Option<Self> {
        if samples.len() < 128 { return None; }
        let mut solution = [0.0; TERMS];
        let fallback = Self::default();
        for _ in 0..5 {
            let mut a = [[0.0f64; TERMS + 1]; TERMS];
            let mut add = |terms: &[(usize, f64)], rhs: f64, weight: f64| {
                for &(i, x) in terms {
                    if i >= TERMS { continue; }
                    for &(j, y) in terms {
                        if j < TERMS { a[i][j] += weight * x * y; }
                    }
                    a[i][TERMS] += weight * x * rhs;
                }
            };
            // The two fixed endpoints have no unknown in the system.
            let knot = |i: usize| if (1..=KNOTS).contains(&i) { i - 1 } else { TERMS };
            for s in samples {
                let [r, g, b] = s.rgb;
                for c in 0..3 {
                    let t = s.rgb[c] as f64 / 16.0;
                    let k = t as usize;
                    let d = t - k as f64;
                    let terms = [(knot(k), 1.0 - d), (knot(k + 1), d),
                                 (KNOTS + 2 * c, (r - g) as f64), (KNOTS + 2 * c + 1, (b - g) as f64)];
                    let rhs = (s.jpeg[c] - s.rgb[c]) as f64;
                    let pred: f64 = terms.iter().map(|&(i, x)| solution.get(i).copied().unwrap_or(0.0) * x).sum();
                    add(&terms, rhs, 1.0 / (1.0 + ((rhs - pred) / 12.0).powi(2)));
                }
            }
            let scale = samples.len() as f64 / 50000.0;
            for k in 0..KNOTS {
                add(&[(k, 1.0)], fallback.tone[k + 1] as f64, 30.0 * scale);
                add(&[(knot(k), 1.0), (k, -2.0), (knot(k + 2), 1.0)], 0.0, 3000.0 * scale);
            }
            for k in KNOTS..TERMS { a[k][k] += 1e6 * scale; }
            // The positive diagonal priors keep this system positive definite.
            for k in 0..TERMS {
                let pivot = a[k];
                for row in &mut a[k + 1..] {
                    let factor = row[k] / pivot[k];
                    for j in k + 1..=TERMS { row[j] -= factor * pivot[j]; }
                }
            }
            for k in (0..TERMS).rev() {
                let known: f64 = (k + 1..TERMS).map(|j| a[k][j] * solution[j]).sum();
                solution[k] = (a[k][TERMS] - known) / a[k][k];
            }
        }
        let mut tone = [0.0; KNOTS + 2];
        for i in 0..KNOTS {
            tone[i + 1] = solution[i] as f32;
        }
        // Reject unrelated previews and reversals of the tone curve.
        if tone.windows(2).any(|w| (w[1] - w[0]).abs() > 14.0) || solution[KNOTS..].iter().any(|v| v.abs() > 0.6) {
            return None;
        }
        let colour = std::array::from_fn(|c| [solution[KNOTS + 2 * c] as f32, solution[KNOTS + 2 * c + 1] as f32]);
        Some(Self { tone, colour })
    }

    pub(super) fn render(&self, image: &Rgb<f32>, look: &Look) -> Rgb<u8> {
        let curve: Vec<_> = (0..=65535).map(|i| {
            let v = srgb_curve(i as f32 / WHITE) * 255.0;
            let k = (v / 16.0) as usize;
            let d = v / 16.0 - k as f32;
            [v, v + self.tone[k] * (1.0 - d) + self.tone[k + 1] * d]
        }).collect();
        let mut m = look.matrix;
        for row in &mut m {
            for c in 0..3 {
                row[c] *= look.white_balance[c] * look.gain;
            }
        }
        let mut out = Rgb::new(image.width, image.height);
        out.data.par_chunks_mut(3 * 4096).zip(image.data.par_chunks(3 * 4096)).for_each(|(o, i)| {
            for (dst, src) in o.chunks_exact_mut(3).zip(i.chunks_exact(3)) {
                let rgb = m.map(|row| {
                    let v = row[0] * src[0] + row[1] * src[1] + row[2] * src[2];
                    curve[(v as u16) as usize]
                });
                let (r, b) = (rgb[0][0] - rgb[1][0], rgb[2][0] - rgb[1][0]);
                for c in 0..3 {
                    dst[c] = (rgb[c][1] + self.colour[c][0] * r + self.colour[c][1] * b + 0.5) as u8;
                }
            }
        });
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_tone_and_hue_even_with_mismatched_patches() {
        let mut chart = Vec::new();
        for grey in (30..220).step_by(2) {
            for red in [-20., 0., 20.] {
                for blue in [-18., 0., 18.] {
                    let grey = grey as f32;
                    let rgb = [grey + red, grey, grey + blue];
                    let curve = |v: f32| v - 16.0 * (v * std::f32::consts::TAU / 256.0).sin();
                    let jpeg = [curve(rgb[0]) - blue * 0.1, curve(grey) + blue * 0.2, curve(rgb[2]) - red * 0.1];
                    chart.push(Sample { rgb, jpeg });
                }
            }
        }
        let source = Rgb {
            width: chart.len(), height: 1,
            data: chart.iter().flat_map(|s| s.rgb.map(|v| WHITE * ((v / 255.0 + 0.055) / 1.055).powf(2.4))).collect(),
        };
        let target: Vec<_> = chart.iter().flat_map(|s| s.jpeg).collect();
        for s in chart.iter_mut().step_by(10) { s.jpeg = [230., 35., 125.]; }
        let look = Look::camera([1.; 3], None, 1.0);
        let error = |style: Style| {
            style.render(&source, &look).data.iter().zip(&target).map(|(&a, b)| (a as f32 - b).abs()).sum::<f32>() / target.len() as f32
        };
        let before = error(Style::default());
        let after = error(Style::fit(&chart).unwrap());
        eprintln!("Camera chart mean absolute display error: {before:.2} built in, {after:.2} fitted");
        assert!(after < 1.0 && after < before * 0.25);
        assert!(Style::fit(&[]).is_none());
    }
}
