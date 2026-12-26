//! The horizon is a path through strong, persistent edges. It gives the neighbourhood
//! of the join, but the mask itself can have holes and overhangs.

use super::*;

/// Maps displayed coordinates back to the sensor, including mirrored EXIF orientations.
#[derive(Clone, Copy)]
pub(super) struct View {
    pub w: usize,
    pub h: usize,
    turn: u16,
}

impl View {
    pub fn new(w: usize, h: usize, turn: u16) -> View {
        if turn >= 5 { View { w: h, h: w, turn } } else { View { w, h, turn } }
    }

    pub fn index(self, x: usize, y: usize) -> usize {
        let x = if matches!(self.turn, 2 | 3 | 6 | 7) { self.w - 1 - x } else { x };
        let y = if matches!(self.turn, 3 | 4 | 7 | 8) { self.h - 1 - y } else { y };
        if self.turn >= 5 { x * self.h + y } else { y * self.w + x }
    }
}

/// Keep only small copies through alignment. A star in the reference should look
/// more like the same star in another photo than the same patch of sensor.
pub(super) struct Samples {
    pub bin: usize,
    pictures: Vec<(usize, Plane<f32>)>,
}

impl Samples {
    pub fn new(w: usize, h: usize) -> Self {
        Self { bin: w.max(h).div_ceil(1400).clamp(2, w.min(h)), pictures: Vec::new() }
    }

    pub fn collect(&mut self, frames: &[Vec<u16>], y0: usize, w: usize, h: usize) {
        let n = frames.len();
        let b = self.bin;
        if y0 == 0 {
            self.pictures = (0..n).filter(|&i| i == n / 2 || (0..5).any(|k| k * (n - 1) / 4 == i))
                .map(|i| (i, Plane::new(w / b, h / b))).collect();
        }
        self.pictures.par_iter_mut().for_each(|(i, image)| {
            for (r, rows) in frames[*i].chunks_exact(w * 3 * b).enumerate() {
                let start = (y0 / b + r) * image.width;
                for line in rows.chunks_exact(w * 3) {
                    for (x, block) in line.chunks_exact(3 * b).enumerate() {
                        let sum: u32 = block.chunks_exact(3).map(|p| p[0] as u32 + 2 * p[1] as u32 + p[2] as u32).sum();
                        image.data[start + x] += sum as f32 / (4 * b * b) as f32;
                    }
                }
            }
        });
    }

    // Positive where the sky fit wins. Compare like sampling footprints (on the
    // grid, rounded to the closest bin) so smooth noisy ground doesn't vote sky.
    fn motion(&self, transforms: &[Option<Homography>]) -> Plane<f32> {
        let reference = &self.pictures.iter().find(|p| p.0 == transforms.len() / 2).unwrap().1;
        let (w, h) = (reference.width, reference.height);
        let mut votes = Plane::new(w, h);
        let b = self.bin as f64;
        votes.data.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
            for (x, v) in row.iter_mut().enumerate() {
                let a = reference.at(x, y);
                for (i, other) in &self.pictures {
                    let Some(t) = transforms[*i] else { continue };
                    let (u, r) = t.apply(((x as f64 + 0.5) * b - 0.5, (y as f64 + 0.5) * b - 0.5));
                    let (u, r) = ((u + 0.5) / b, (r + 0.5) / b);
                    if u >= 0.0 && u < w as f64 && r >= 0.0 && r < h as f64 {
                        let still = (a - other.at(x, y)).abs();
                        let moving = (a - other.at(u as usize, r as usize)).abs();
                        *v += (still - moving) / (still + moving + 0.12 * a + 8.0);
                    }
                }
            }
        });
        votes
    }

    /// Check for a bump by searching for the same contrast edges in the lower part
    /// of the view. A featureless foreground gives no evidence of a bump.
    pub fn moved(&self, turn: u16, middle: usize) -> bool {
        let reference = &self.pictures.iter().find(|p| p.0 == middle).unwrap().1;
        let view = View::new(reference.width, reference.height, turn);
        let (w, h) = (view.w, view.h);
        if w < 40 || h < 60 { return false; }
        let mut edges = Vec::new();
        for y in (h * 2 / 3..h - 8).step_by(2) {
            for x in (8..w - 8).step_by(2) {
                let value = |x, y| reference.data[view.index(x, y)];
                let v = value(x, y);
                let d = (v - value(x + 1, y)).abs().max((v - value(x, y + 1)).abs());
                if d > 0.35 * v + 40.0 {
                    edges.push((x, y, v));
                }
            }
        }
        if edges.len() < w / 4 { return false; }
        self.pictures.iter().any(|(i, other)| {
            if *i == middle { return false; }
            let cost = |dx: i32, dy: i32| {
                edges.iter().step_by(edges.len().div_ceil(1500)).map(|&(x, y, v)| {
                    let at = view.index((x as i32 + dx) as usize, (y as i32 + dy) as usize);
                    let u = other.data[at];
                    ((v - u).abs() / (v + u + 50.0)).min(0.5)
                }).sum::<f32>()
            };
            let still = cost(0, 0);
            (-7..=7).any(|y| (-7..=7).any(|x| cost(x, y) < still * 0.45))
        })
    }

    /// Haze and the glow above a ridge do not rotate with the stars. Restore
    /// the broad variation of the middle photo. A median over many bins keeps
    /// stars, trails and sensor noise out of the correction.
    pub fn restore_glow(&self, sky: &mut Rgb<u16>, mask: &Plane<u8>, middle: usize) {
        let reference = &self.pictures.iter().find(|p| p.0 == middle).unwrap().1;
        let (w, h) = (reference.width, reference.height);
        let b = self.bin;
        let base = stars::luminance(sky, b);
        let tile = 8;
        let (tw, th) = (w.div_ceil(tile), h.div_ceil(tile));
        let gain: Vec<f32> = (0..tw * th).into_par_iter().map(|i| {
            let (left, top) = (i % tw * tile, i / tw * tile);
            let mut ratios = [0.0; 64];
            let mut n = 0;
            for y in top..(top + tile).min(h) {
                for x in left..(left + tile).min(w) {
                    if mask.at(x * b, y * b) == 0 { continue; }
                    ratios[n] = (reference.at(x, y) + 10.0) / (base.at(x, y) + 10.0);
                    n += 1;
                }
            }
            if n < 24 { return 1.0; }
            let median = *ratios[..n].select_nth_unstable_by(n / 2, f32::total_cmp).1;
            median.clamp(0.80, 1.25)
        }).collect();
        let loc = |x: usize, n: usize| {
            let g = ((x as f32 + 0.5) / (tile * b) as f32 - 0.5).clamp(0.0, (n - 1) as f32);
            (g as usize, (g as usize + 1).min(n - 1), g.fract())
        };
        sky.data.par_chunks_mut(mask.width * 3).enumerate().for_each(|(y, row)| {
            let (t, d, fy) = loc(y, th);
            for (x, px) in row.chunks_exact_mut(3).enumerate() {
                if mask.at(x, y) == 0 { continue; }
                let (l, r, fx) = loc(x, tw);
                let along = |j| gain[j * tw + l] * (1.0 - fx) + gain[j * tw + r] * fx;
                let scale = along(t) * (1.0 - fy) + along(d) * fy;
                for v in px { *v = (*v as f32 * scale + 0.5) as u16; }
            }
        });
    }

    pub fn find(&self, ground: &Rgb<u16>, transforms: &[Option<Homography>], turn: u16) -> Plane<u8> {
        let guide = stars::luminance(ground, self.bin);
        let motion = self.motion(transforms);
        let small = View::new(guide.width, guide.height, turn);
        let view = View::new(ground.width, ground.height, turn);
        let coarse = horizon(small, &guide, &motion);
        // A trunk can look like a vertical wall. Leave narrow spires to the
        // full-size pass, which also sees the sky on either side of the trunk.
        let path: Vec<_> = (0..small.w).map(|x| {
            let r = (small.w / 32).max(10);
            let mut around = coarse[x.saturating_sub(r)..(x + r).min(small.w)].to_vec();
            let mid = around.len() / 2;
            let nearby = *around.select_nth_unstable(mid).1;
            if coarse[x] + r * 2 < nearby { nearby } else { coarse[x] }
        }).collect();
        let (w, h, b) = (view.w, view.h, self.bin);
        let mut sky = Plane::new(ground.width, ground.height);
        let level = |x, y| {
            let px = &ground.data[3 * view.index(x, y)..][..3];
            (px[0] as f32 + 3.0 * px[1] as f32 + px[2] as f32) * 0.2
        };
        // Estimate unobstructed sky separately at each height. A high quantile
        // sees through twigs, while the top few percent include stars and lights.
        let tile = 8 * b;
        let tw = w.div_ceil(tile);
        let light: Vec<f32> = (0..tw * h.div_ceil(tile)).into_par_iter().map(|i| {
            let (cx, cy) = (i % tw * 8 + 4, i / tw * 8 + 4);
            let mut values = Vec::with_capacity(400);
            for x in cx.saturating_sub(12)..(cx + 12).min(small.w) {
                let end = path[x].saturating_sub(1);
                let mid = cy.min(end.saturating_sub(4));
                for y in mid.saturating_sub(5)..(mid + 5).min(end) {
                    values.push(guide.data[small.index(x, y)]);
                }
            }
            if values.is_empty() { return 0.0; }
            let q = values.len() * 3 / 4;
            *values.select_nth_unstable_by(q, f32::total_cmp).1
        }).collect();

        // Refine the coarse edge on the full-resolution stationary image. Require
        // support from other dark pixels for fine detail away from the main ridge.
        let mut dark = vec![false; w * h];
        dark.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
            for (x, v) in row.iter_mut().enumerate() {
                let edge = path[(x / b).min(small.w - 1)] * b;
                let local = light[(y / tile) * tw + x / tile];
                *v = y > edge + 4 * b || level(x, y) < local * 0.68;
            }
        });
        for x in 0..w {
            let edge = path[(x / b).min(small.w - 1)] * b;
            let mut last = edge.min(h);
            // Do not turn a bright window below the roof into a hole in the ground.
            for y in edge.saturating_sub(3 * b)..(edge + 4 * b).min(h.saturating_sub(2)) {
                if dark[y * w + x] && dark[(y + 1) * w + x] && dark[(y + 2) * w + x] {
                    last = y;
                    break;
                }
            }
            for y in 0..last {
                if dark[y * w + x] {
                    let support = (y.saturating_sub(2)..=(y + 2).min(h - 1)).map(|j| {
                        dark[j * w + x.saturating_sub(2)..=j * w + (x + 2).min(w - 1)].iter().filter(|&&d| d).count()
                    }).sum::<usize>();
                    if support >= 3 || y + 1 == last { continue; }
                }
                sky.data[view.index(x, y)] = 255;
            }
        }
        sky
    }
}

/// Best path across the view. Integrate the motion votes down each column and
/// reward placing the boundary on a step in light. A capped slope penalty permits
/// a vertical wall without chasing isolated points of light.
fn horizon(view: View, guide: &Plane<f32>, motion: &Plane<f32>) -> Vec<usize> {
    let (w, h) = (view.w, view.h);
    let mut previous = vec![0.0f32; h + 1];
    let mut next = previous.clone();
    let mut from = vec![0usize; w * (h + 1)];
    let best = |a: &[f32]| (0..a.len()).max_by(|&i, &j| a[i].total_cmp(&a[j])).unwrap();
    for x in 0..w {
        let top = best(&previous);
        let mut evidence = 0.0;
        for y in 0..=h {
            let mut pred = top;
            let mut score = previous[top] - 7.0;
            for k in y.saturating_sub(4)..=(y + 4).min(h) {
                let candidate = previous[k] - 0.28 * y.abs_diff(k) as f32;
                if candidate > score {
                    (score, pred) = (candidate, k);
                }
            }
            from[x * (h + 1) + y] = pred;
            let at = |j| guide.data[view.index(x, j)];
            let step = if y >= 2 && y + 1 < h {
                let a = at(y - 1) + at(y - 2);
                let b = at(y) + at(y + 1);
                let lower = (2..=9).map(|d| at((y + d).min(h - 1))).sum::<f32>() * 0.25;
                let b = b * 0.5 + lower * 0.5;
                ((a - b) / (a + b + 40.0)).max(0.0)
            } else { 0.0 };
            next[y] = score + evidence + 4.0 * step + if y == h { 0.6 } else { 0.0 };
            if y < h {
                evidence += 0.025 * motion.data[view.index(x, y)].clamp(-1.0, 1.0);
            }
        }
        std::mem::swap(&mut previous, &mut next);
    }
    let mut path = vec![0; w];
    let mut y = best(&previous);
    for x in (0..w).rev() {
        path[x] = y;
        y = from[x * (h + 1) + y];
    }
    path
}
