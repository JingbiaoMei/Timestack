//! Treat highlights before cutting the pyramid reconstruction off at display white.
//! The last clear exposure often has only a single Bayer sample across a twig. In
//! these areas colour cannot carry as much detail as brightness.

use super::*;

/// Keep the neutral part of the linear highlights through the pyramid. A
/// saturated colour alone must not make a white spot. At an aligned edge the
/// shortest exposure covering this pixel may differ from the bracket's.
pub(super) fn light(scene: &Rgb<f32>, frames: &[Frame], wb: [f32; 3]) -> Vec<u16> {
    let mut order: Vec<_> = frames.iter().collect();
    order.sort_by(|a, b| a.exposure.total_cmp(&b.exposure));
    let scale = 1.0 / (0.975 * wb[0].min(wb[1]).min(wb[2]));
    let mut out = vec![0; scene.width * scene.height];
    out.par_chunks_mut(scene.width).enumerate().for_each(|(y, row)| {
        for (x, (level, p)) in row.iter_mut().zip(scene.row(y).chunks_exact(3)).enumerate() {
            let gain = order.iter().find(|f| f.inside[y].contains(&x)).unwrap().exposure;
            let neutral = (p[0] * wb[0]).min(p[1] * wb[1]).min(p[2] * wb[2]);
            *level = (neutral * gain * scale + 0.5) as u16;
        }
    });
    out
}

fn ramp(v: f32) -> f32 {
    let t = v.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

pub(super) fn picture<T: Copy + Default + Send>(
    fusion: &Fusion, fitted: bool, light: &[u16], encode: impl Fn(f32) -> T + Sync,
) -> Rgb<T> {
    let source = fusion.picture(0, |v| (v * 128.0 + 0.5) as u16);
    let (w, h) = (source.width, source.height);
    let highlights = Highlights::new(&source, light);
    let mut image = Rgb::new(w, h);
    image.data.par_chunks_mut(w * 3 * 32).enumerate().for_each(|(strip, dst)| {
        let start = strip * 32;
        let rows = dst.len() / (w * 3);
        // A separable binomial filter, using only the two extra rows on each side.
        let mut lines = vec![0.0f32; (rows + 4) * w * 3];
        for (dy, line) in lines.chunks_exact_mut(w * 3).enumerate() {
            let row = source.row((start + dy).saturating_sub(2).min(h - 1));
            for x in 0..w {
                let left = x.saturating_sub(1) * 3;
                let right = (x + 1).min(w - 1) * 3;
                let far_left = x.saturating_sub(2) * 3;
                let far_right = (x + 2).min(w - 1) * 3;
                for c in 0..3 {
                    line[x * 3 + c] = (6.0 * row[x * 3 + c] as f32 + 4.0 * (row[left + c] as f32 + row[right + c] as f32)
                        + row[far_left + c] as f32 + row[far_right + c] as f32) / (128.0 * 256.0);
                }
            }
        }
        for (dy, row) in dst.chunks_exact_mut(w * 3).enumerate() {
            let src = source.row(start + dy);
            let above = &lines[dy * w * 3..];
            for (x, pixel) in row.chunks_exact_mut(3).enumerate() {
                let offset = x * 3;
                let smooth: [f32; 3] = std::array::from_fn(|c| {
                    let p = &above[offset + c..];
                    p[0] + p[12 * w] + 4.0 * (p[3 * w] + p[9 * w]) + 6.0 * p[6 * w]
                });
                let rgb: [f32; 3] = std::array::from_fn(|c| src[offset + c] as f32 / 128.0);
                let grey = |p: [f32; 3]| 0.299 * p[0] + 0.587 * p[1] + 0.114 * p[2];
                let level = grey(smooth);
                let bright = ramp((level - 130.0) / 80.0);
                let colour = 0.25 + 0.75 * bright;
                let residual = grey(rgb) - level;
                // Restore a strong step across the filter even if its centre
                // is near white. Tiny alternating deviations have no such step.
                let side = |xx: usize| src[xx * 3 + 1];
                let end = |yy: usize| source.row(yy)[offset + 1];
                let across = side(x.saturating_sub(2)).abs_diff(side((x + 2).min(w - 1)));
                let along = end((start + dy).saturating_sub(2)).abs_diff(end((start + dy + 2).min(h - 1)));
                let edge = ((across.max(along) as f32 / 128.0 - 65.0) / 55.0).clamp(0.0, 1.0);
                let detail = (0.15 - 0.04 * bright + 0.80 * bright * edge) * residual;
                let mut value: [f32; 3] = std::array::from_fn(|c| rgb[c] + colour * (smooth[c] - rgb[c]) + detail);
                let [glow, falloff] = if level > 110.0 {
                    highlights.correct(x, start + dy, &mut value)
                } else { [0.0; 2] };
                // Fusion lifts the darker tones and reduces saturation compared to
                // the camera rendering. Restore both without pushing up the peak.
                if fitted {
                    let peak = value[0].max(value[1]).max(value[2]);
                    let lift = (peak * 0.08).min(4.0) * ((240.0 - level) / 55.0).clamp(0.0, 1.0);
                    let saturation = 0.035 + 0.105 * ((peak - 110.0) / 90.0).clamp(0.0, 1.0);
                    for v in &mut value { *v += saturation * (*v - peak) - lift; }
                }
                // In a large white patch the fusion pyramid can put the middle
                // below its rim. Return to measured light at the top of the
                // range. Its last stop occupies sixteen display levels.
                let q = light[(start + dy) * w + x] as f32 / WHITE;
                let use_light = ramp((q - 0.30) / 0.50);
                let white = 255.0 - 32.0 * (1.0 - q);
                // A short exposure can resolve sharp rays within the glow.
                // Round the ramp off at white there, letting the distance
                // from the burnt core carry the first part of the fall.
                let floor = 255.0 - 32.0 * (1.0 - q).powi(3) * falloff;
                let pale = value[0].min(value[1]).min(value[2]);
                let glow = glow * ramp((pale - 200.0) / 32.0);
                for c in 0..3 {
                    let high = if fitted { (value[c] - 222.0).max(0.0) } else { 0.0 };
                    let fused = value[c] - high * high / (high + 90.0);
                    let v = fused + use_light * (white - fused);
                    pixel[c] = encode(v + glow * (floor - v).max(0.0));
                }
            }
        }
    });
    image
}

/// Opposite fringes either side of a bright edge cancel over a wider window than
/// demosaic noise. Estimate local colour and the fraction close to white in 8 px
/// cells. Averages over three cells give a 24 px footprint without a large blur.
struct Highlights {
    w: usize,
    h: usize,
    cells: Vec<[f32; 5]>,
}

impl Highlights {
    fn new(image: &Rgb<u16>, light: &[u16]) -> Self {
        let w = image.width.div_ceil(8);
        let h = image.height.div_ceil(8);
        let mut blocks = vec![[0.0; 3]; w * h];
        let mut distances = vec![[f32::INFINITY; 2]; w * h];
        blocks.par_chunks_mut(w).zip(distances.par_chunks_mut(w)).enumerate().for_each(|(y, (row, dist))| {
            for (x, cell) in row.iter_mut().enumerate() {
                let mut n = 0.0;
                let mut sum = 0u32;
                let mut darkest = u16::MAX;
                let left = x * 8;
                let right = (left + 8).min(image.width);
                for yy in y * 8..(y * 8 + 8).min(image.height) {
                    let start = yy * image.width;
                    for &q in &light[start + left..start + right] {
                        sum += q as u32;
                        darkest = darkest.min(q);
                    }
                    for p in image.row(yy)[left * 3..right * 3].chunks_exact(3) {
                        let [r, g, b] = [p[0], p[1], p[2]].map(|v| (v as f32 / 128.0).min(255.0));
                        cell[0] += r - g;
                        cell[1] += b - g;
                        cell[2] += ((r.min(g).min(b) - 225.0) / 20.0).clamp(0.0, 1.0);
                        n += 1.0;
                    }
                }
                cell.iter_mut().for_each(|c| *c /= n);
                // Require near clipping on average across the cell.
                // Even a single dark sample can be a twig crossing the sky.
                if sum as f32 >= 0.975 * WHITE * n { dist[x][0] = 0.0; }
                if (darkest as f32) < 0.16 * WHITE || cell[2] < 0.05 { dist[x][1] = 0.0; }
            }
        });
        spread(&mut distances, w);
        let mut cells = vec![[0.0; 5]; w * h];
        cells.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
            for (x, cell) in row.iter_mut().enumerate() {
                let mut n = 0.0;
                for yy in y.saturating_sub(1)..(y + 2).min(h) {
                    for xx in x.saturating_sub(1)..(x + 2).min(w) {
                        for i in 0..3 { cell[i] += blocks[yy * w + xx][i]; }
                        n += 1.0;
                    }
                }
                for c in &mut cell[..3] { *c /= n; }
                // Reach white gradually over 32 cells. Fade back to the
                // ordinary shoulder in the next 40. Leave a wider margin
                // around foreground detail as the glow spreads out.
                let [core, edge] = distances[y * w + x];
                let room = edge.min(w.min(h) as f32 * 0.5);
                cell[3] = ramp((72.0 - core) / 40.0) * ramp((room - 6.0 - core / 8.0) / 18.0);
                cell[4] = ramp(core / 32.0);
            }
        });
        Self { w, h, cells }
    }

    /// Interpolate colour and glow together on the same grid.
    fn correct(&self, x: usize, y: usize, rgb: &mut [f32; 3]) -> [f32; 2] {
        let pos = |i: usize, n: usize| {
            let at = ((i as f32 - 3.5) / 8.0).max(0.0);
            let first = at as usize;
            (first, (first + 1).min(n - 1), at - first as f32)
        };
        let (x0, x1, dx) = pos(x, self.w);
        let (y0, y1, dy) = pos(y, self.h);
        let [red, blue, white, glow, falloff] = std::array::from_fn(|c| {
            let row = |y: usize| self.cells[y * self.w + x0][c] * (1.0 - dx) + self.cells[y * self.w + x1][c] * dx;
            row(y0) * (1.0 - dy) + row(y1) * dy
        });
        let r = rgb[0] - rgb[1];
        let b = rgb[2] - rgb[1];
        // Preserve saturated objects. Change only the chroma of pale highlights.
        let strength = (white * 12.0).min(1.0) * ((64.0 - r.abs().max(b.abs())) / 24.0).clamp(0.0, 1.0)
            * ((rgb[1] - 120.0) / 48.0).clamp(0.0, 1.0);
        let dr = strength * (red - r);
        let db = strength * (blue - b);
        let dg = -0.299 * dr - 0.114 * db;
        rgb[0] += dr + dg;
        rgb[1] += dg;
        rgb[2] += db + dg;
        [glow, falloff]
    }
}

/// Distances in cells to the nearest burnt core and to the edge of the
/// bright area. Reverse both axes for the second half of a chamfer transform.
fn spread(distance: &mut [[f32; 2]], w: usize) {
    if !distance.iter().any(|d| d[0] == 0.0) { return; }
    for _ in 0..2 {
        for i in 0..distance.len() {
            let x = i % w;
            let mut d = distance[i];
            let mut visit = |j: usize, cost: f32| {
                for k in 0..2 { d[k] = d[k].min(distance[j][k] + cost); }
            };
            if x > 0 { visit(i - 1, 1.0); }
            if i >= w {
                if x > 0 { visit(i - w - 1, std::f32::consts::SQRT_2); }
                visit(i - w, 1.0);
                if x + 1 < w { visit(i - w + 1, std::f32::consts::SQRT_2); }
            }
            distance[i] = d;
        }
        distance.reverse();
    }
}
