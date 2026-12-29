//! The horizon is a path through strong, persistent edges. It gives the neighbourhood
//! of the join, but the mask itself can have holes and overhangs.

use super::*;

#[path = "regions.rs"]
mod regions;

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

    fn upright(self, x: usize, y: usize) -> (usize, usize) {
        let (x, y) = if self.turn >= 5 { (y, x) } else { (x, y) };
        let x = if matches!(self.turn, 2 | 3 | 6 | 7) { self.w - 1 - x } else { x };
        let y = if matches!(self.turn, 3 | 4 | 7 | 8) { self.h - 1 - y } else { y };
        (x, y)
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

    // Positive where the sky fit wins. Compare detail, because even a smooth
    // glow or falloff at the edge of a lens stays fixed as the sky rotates.
    // Use the nearest bin for both fits so the moving one gets no smoothing.
    fn motion(&self, transforms: &[Option<Homography>]) -> Plane<f32> {
        let reference = &self.pictures.iter().find(|p| p.0 == transforms.len() / 2).unwrap().1;
        let (w, h) = (reference.width, reference.height);
        let mut votes = Plane::new(w, h);
        let b = self.bin as f64;
        // A one-bin difference loses coarse ground texture in the noise.
        let detail = |p: &Plane<f32>, x: usize, y: usize| {
            p.at(x, y) - 0.25 * (p.at(x.saturating_sub(3), y) + p.at((x + 3).min(w - 1), y)
                + p.at(x, y.saturating_sub(3)) + p.at(x, (y + 3).min(h - 1)))
        };
        votes.data.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
            for (x, v) in row.iter_mut().enumerate() {
                let a = detail(reference, x, y);
                let noise = 0.12 * reference.at(x, y) + 8.0;
                let mut count = 0;
                for (i, other) in &self.pictures {
                    if *i == transforms.len() / 2 { continue; }
                    let Some(t) = transforms[*i] else { continue };
                    let (u, r) = t.apply(((x as f64 + 0.5) * b - 0.5, (y as f64 + 0.5) * b - 0.5));
                    let (u, r) = ((u + 0.5) / b, (r + 0.5) / b);
                    if u >= 0.0 && u < w as f64 && r >= 0.0 && r < h as f64 {
                        let still = (a - detail(other, x, y)).abs();
                        let moving = (a - detail(other, u as usize, r as usize)).abs();
                        *v += (still - moving) / (still + moving + noise);
                        count += 1;
                    }
                }
                *v *= 2.0 / count.max(2) as f32;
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

    /// Edge strength in the stationary stack, discounted if individual photos
    /// disagree about the sign or size. A passing star makes a poor boundary.
    fn stationary(&self, guide: &Plane<f32>, view: View, ground: &Rgb<u16>) -> (Plane<f32>, Plane<f32>) {
        let (w, h) = (view.w, view.h);
        // The sky can meet a surface at the same luminance. Compare colour
        // on the stationary stack, averaging over a bin before taking a ratio.
        let mut hue = Plane::new(guide.width, guide.height);
        let b = self.bin;
        hue.data.par_chunks_mut(guide.width).enumerate().for_each(|(y, row)| {
            for (x, v) in row.iter_mut().enumerate() {
                let (mut red, mut blue) = (0u32, 0u32);
                for r in y * b..(y + 1) * b {
                    for px in ground.row(r)[3 * x * b..3 * (x + 1) * b].chunks_exact(3) {
                        red += px[0] as u32;
                        blue += px[2] as u32;
                    }
                }
                *v = (red as f32 - blue as f32) / ((red + blue) as f32 + 240.0 * (b * b) as f32);
            }
        });
        let mut edges = Plane::new(w, h);
        edges.data.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
            if y < 2 || y + 1 >= h { return; }
            for (x, score) in row.iter_mut().enumerate() {
                let idx = [y - 2, y - 1, y, y + 1].map(|r| view.index(x, r));
                let step = |img: &Plane<f32>| {
                    let [a, b, c, d] = idx.map(|i| img.data[i]);
                    (a + b - c - d) / (a + b + c + d + 100.0)
                };
                let delta = step(guide);
                let [r, s, t, u] = idx.map(|i| hue.data[i]);
                let colour = (r + s - t - u) * 0.5;
                if delta.abs() < 0.025 && colour.abs() < 0.045 { continue; }
                let agreed: f32 = self.pictures.iter().map(|(_, p)| (step(p) * delta.signum() / delta.abs().max(0.01)).clamp(0.0, 1.0)).sum();
                let consistency = agreed / self.pictures.len() as f32;
                // A twig has two edges and the same sky on both sides.
                // Keep it for the fine mask, without cutting off the gaps below.
                let side = |above: bool, img: &Plane<f32>| {
                    let mut v = [0.0; 9];
                    for (d, a) in v.iter_mut().enumerate() {
                        let j = if above { y.saturating_sub(d + 3) } else { (y + d + 2).min(h - 1) };
                        *a = img.data[view.index(x, j)];
                    }
                    *v.select_nth_unstable_by(4, f32::total_cmp).1
                };
                let (a, b) = (side(true, guide), side(false, guide));
                let broad = (a - b) / (a + b + 50.0);
                let support = (broad * delta.signum() / delta.abs().max(0.01)).clamp(0.0, 1.0);
                *score = ((delta.abs() - 0.025) * 9.0).min(1.0) * consistency.powi(2) * support.powi(2);
                if colour.abs() > 0.045 {
                    let change = (side(true, &hue) - side(false, &hue)) * colour.signum();
                    let contrast = colour.abs().min(change);
                    *score = score.max(((contrast - 0.045) * 9.0).min(1.0)).max(0.0);
                }
            }
        });
        (edges, hue)
    }

    pub fn foreground(&self, guide: &Plane<f32>, ground: &Rgb<u16>, turn: u16) -> Option<(Plane<u8>, bool)> {
        regions::textured(guide, View::new(guide.width, guide.height, turn), ground, self.bin)
    }

    pub fn find(&self, guide: &Plane<f32>, ground: &Rgb<u16>, transforms: &[Option<Homography>], stars: &[Star], turn: u16) -> (Plane<u8>, bool) {
        let motion = self.motion(transforms);
        let small = View::new(guide.width, guide.height, turn);
        let view = View::new(ground.width, ground.height, turn);
        let anchors: Vec<_> = stars.iter().map(|s| view.upright(s.x.round() as usize, s.y.round() as usize)).collect();
        let mut depth = vec![0; small.w];
        for &(x, y) in &anchors {
            let i = (x / self.bin).min(small.w - 1);
            depth[i] = depth[i].max(y / self.bin + 1);
        }
        let (edges, hue) = self.stationary(guide, small, ground);
        let coarse = horizon(small, guide, &edges, &motion, &depth);
        // A trunk can look like a vertical wall. Leave narrow spires to the
        // full-size pass, which also sees the sky on either side of the trunk.
        let path: Vec<_> = (0..small.w).map(|x| {
            let r = (small.w / 32).max(10);
            let mut around = coarse[x.saturating_sub(r)..(x + r).min(small.w)].to_vec();
            let mid = around.len() / 2;
            let nearby = *around.select_nth_unstable(mid).1;
            if coarse[x] + r * 2 < nearby { nearby } else { coarse[x] }
        }).collect();
        let lower: Vec<_> = (0..small.w).map(|x| {
            below_twigs(small, x, path[x], guide, &hue, &edges)
        }).collect();
        // A bin straddling a wall mixes two materials and can resemble
        // sky. Only extend a gap if another column sees its lower edge.
        let mut path: Vec<_> = (0..small.w).map(|x| {
            let supported = (x.saturating_sub(2)..=(x + 2).min(small.w - 1))
                .any(|k| k != x && lower[k].abs_diff(lower[x]) <= 4);
            if supported { lower[x] } else { path[x] }
        }).collect();
        let faint = regions::distant(small, guide, &depth, &mut path);
        let canopy = regions::canopy(small, guide, &hue, &mut path);
        let mut sky = self.refine(ground, view, guide, small, &path, canopy);
        // A matched star can fall in a slit narrower than a bin.
        let mut conflicts = 0;
        for (x, y) in anchors {
            let p = view.index(x, y);
            if sky.data[p] == 0 { conflicts += 1; }
            sky.data[p] = 255;
        }
        let weak = path.iter().enumerate().filter(|&(x, &y)| {
            y > 0 && y < small.h && edges.at(x, y) < 0.2
        }).count();
        let uncertain = faint || conflicts > 0 || stars.len() < 24 || weak * 5 > small.w
            || unsupported(small, &depth, &path, &edges);
        (sky, uncertain)
    }

    fn refine(&self, ground: &Rgb<u16>, view: View, guide: &Plane<f32>, small: View, path: &[usize], canopy: Option<(f32, f32)>) -> Plane<u8> {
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

        // A street lamp can have the same size and peak as a star. Look
        // for bright cores that persist in the same bin across the sequence,
        // then follow the bright outline on the full-resolution picture.
        let mut lights = vec![false; small.w * small.h];
        for y in 0..small.h {
            for x in 0..small.w {
                let i = small.index(x, y);
                let local = light[y / 8 * tw + x / 8];
                if local == 0.0 || guide.data[i] < 3.0 * local { continue; }
                let mut low = f32::MAX;
                let mut high = 0.0f32;
                for (_, p) in &self.pictures {
                    low = low.min(p.data[i]);
                    high = high.max(p.data[i]);
                }
                if low > 0.7 * high && low > 2.5 * local {
                    for j in y.saturating_sub(1)..=(y + 1).min(small.h - 1) {
                        lights[j * small.w + x.saturating_sub(1)..=j * small.w + (x + 1).min(small.w - 1)].fill(true);
                    }
                }
            }
        }

        // Require neighbouring support for fine detail above the main ridge.
        let mut detail = vec![false; w * h];
        detail.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
            for (x, v) in row.iter_mut().enumerate() {
                let column = (x / b).min(small.w - 1);
                let edge = path[column] * b;
                let local = light[(y / tile) * tw + x / tile];
                // When a bright trunk fills most of the tile its brightness
                // is no longer an estimate of the sky seen between twigs.
                let local = canopy.map_or(local, |(sky, _)| local.min(1.25 * sky));
                let lamp = lights[(y / b).min(small.h - 1) * small.w + column];
                let value = level(x, y);
                // Green has the most samples and less colour bleed
                // than red at the edge of a warm, backlit branch.
                let branch = canopy.is_some_and(|(sky, tint)| {
                    let p = &ground.data[3 * view.index(x, y)..];
                    let colour = (p[0] as f32 - p[2] as f32) / (p[0] as f32 + p[2] as f32 + 240.0);
                    p[1] as f32 > sky * 2.95 && (colour - tint).abs() > 0.22
                });
                // A broad sweep of light can vary faster than the tile
                // spacing. Only a sharp drop or a narrow stem is a twig.
                let dark = value < local * 0.68 && (value < local * 0.43 || y + 3 * b >= edge || {
                    let d = 3 * b;
                    value < 0.76 * level(x.saturating_sub(d), y).max(level((x + d).min(w - 1), y))
                        .max(level(x, y.saturating_sub(d))).max(level(x, (y + d).min(h - 1)))
                });
                *v = y > edge + 4 * b || (dark && canopy.is_none_or(|(sky, _)| value < 0.48 * sky))
                    || branch || (lamp && canopy.is_none() && value > local * 1.65);
            }
        });
        let mut skyline = Vec::with_capacity(w);
        for x in 0..w {
            let edge = path[(x / b).min(small.w - 1)] * b;
            let mut last = edge.min(h);
            let band = if x > b && x + b < w &&
                path[(x - b) / b].abs_diff(path[((x + b) / b).min(small.w - 1)]) <= 3 { b + 1 } else { 3 * b };
            if edge >= 2 * b && path[(x / b).min(small.w - 1)] < small.h {
                // In the narrow band around the path, compare both sides of
                // each possible boundary. Prefer a step that persists.
                let mut best = 0.0;
                for y in edge.saturating_sub(band).max(3)..(edge + band).min(h.saturating_sub(3)) {
                    let a = level(x, y - 1);
                    let d = level(x, y);
                    let above = (a + level(x, y - 2) + level(x, y - 3)) / 3.0;
                    let below = (d + level(x, y + 1) + level(x, y + 2)) / 3.0;
                    let score = ((a - d) * (above - below)).max(0.0).sqrt()
                        / (above + below + 80.0) / (1.0 + 0.22 * y.abs_diff(edge) as f32);
                    if score > best { best = score; last = y; }
                }
            } else if path[(x / b).min(small.w - 1)] == small.h {
                last = h;
            }
            skyline.push(last);
        }
        for (x, &last) in skyline.iter().enumerate() {
            // A star on the boundary can shift the strongest local edge
            // by several pixels. Interpolate only between agreeing sides.
            let last = if x >= 3 && x + 3 < w {
                let (l, r) = (skyline[x - 3], skyline[x + 3]);
                if l.abs_diff(r) <= 5 && last.abs_diff((l + r) / 2) > 2 { (l + r) / 2 } else { last }
            } else { last };
            for y in 0..last {
                if detail[y * w + x] {
                    let support = (y.saturating_sub(2)..=(y + 2).min(h - 1)).map(|j| {
                        detail[j * w + x.saturating_sub(2)..=j * w + (x + 2).min(w - 1)].iter().filter(|&&d| d).count()
                    }).sum::<usize>();
                    if support >= 3 || y + 1 == last { continue; }
                }
                sky.data[view.index(x, y)] = 255;
            }
        }
        sky
    }
}

/// Two trunks or walls can enclose a gap too narrow to justify both jumps
/// in the path. Follow the same sky through thin obstructions to a lower
/// stationary edge. Stop as soon as a continuous strip changes appearance.
fn below_twigs(view: View, x: usize, cut: usize, guide: &Plane<f32>, hue: &Plane<f32>, edges: &Plane<f32>) -> usize {
    if cut < 8 || cut + 6 >= view.h { return cut; }
    let median = |plane: &Plane<f32>| {
        let mut values = Vec::with_capacity(65);
        for i in x.saturating_sub(2)..=(x + 2).min(view.w - 1) {
            for j in cut.saturating_sub(15)..cut - 2 {
                values.push(plane.data[view.index(i, j)]);
            }
        }
        let mid = values.len() / 2;
        *values.select_nth_unstable_by(mid, f32::total_cmp).1
    };
    let sky = median(guide);
    let colour = median(hue);
    let mut last = cut;
    let mut same = 0;
    let mut boundary = cut;
    for y in cut..view.h {
        if y > last + 5 { break; }
        if same >= 5 && 2 * same > y - cut && edges.at(x, y) > 0.45 {
            boundary = y;
        }
        let matches = |k| {
            let i = view.index(k, y);
            let value = guide.data[i];
            (value - sky).abs() < 0.18 * (value + sky) && (hue.data[i] - colour).abs() < 0.095
        };
        // A slanting branch can cover a whole bin in this column.
        if matches(x) || (x > 0 && x + 1 < view.w && matches(x - 1) && matches(x + 1)) {
            last = y;
            same += 1;
        }
    }
    boundary
}

/// Look for broad regions with no proof. A track supports the sky above it
/// and a persistent edge supports the ground below it. An apparently empty
/// sky can also be a foreground matching the sky in colour and brightness.
fn unsupported(view: View, depth: &[usize], path: &[usize], edges: &Plane<f32>) -> bool {
    let (w, h) = (view.w, view.h);
    let mut unknown = 0;
    for tile in 0..10 {
        let start = tile * w / 10;
        let end = (tile + 1) * w / 10;
        let reach = depth[start..end].iter().copied().max().unwrap_or(0);
        let mut supported = 0;
        for x in start..end {
            let y = path[x];
            if y < h && edges.at(x, y) > 0.3 { supported += 1; }
        }
        for x in start..end {
            unknown += path[x].saturating_sub(reach + h / 10);
            if supported * 3 < end - start { unknown += h - path[x]; }
        }
    }
    unknown * 6 > w * h
}

/// Trace a path with one transition per column. A jump along a supported
/// edge lets a cliff reach the top of the picture. Each candidate assigns
/// whole regions above and below it, including blank areas without texture.
fn horizon(view: View, guide: &Plane<f32>, edges: &Plane<f32>, motion: &Plane<f32>, depth: &[usize]) -> Vec<usize> {
    let (w, h) = (view.w, view.h);
    // Carry support through blank sky. Let strong edges cut across
    // these neighbourhoods at the side of a building or a cliff.
    let mut cover = depth.to_vec();
    for x in 1..w { cover[x] = cover[x].max(cover[x - 1].saturating_sub(2)); }
    for x in (0..w - 1).rev() { cover[x] = cover[x].max(cover[x + 1].saturating_sub(2)); }
    let mut previous = vec![0.0f32; h + 1];
    let mut next = previous.clone();
    let mut from = vec![0usize; w * (h + 1)];
    let mut crossing = vec![0.0; h + 1];
    let best = |a: &[f32]| (0..a.len()).max_by(|&i, &j| a[i].total_cmp(&a[j])).unwrap();
    for x in 0..w {
        let top = best(&previous);
        // Charge for cutting through a featureless region at the side of
        // a sparse star field. A vertical cliff or wall pays only the base
        // cost along rows where it actually has a visible edge.
        for y in 0..h {
            let a = guide.data[view.index(x.saturating_sub(2), y)];
            let b = guide.data[view.index((x + 1).min(w - 1), y)];
            crossing[y + 1] = crossing[y] + (0.09 - (a - b).abs() / (a + b + 60.0)).max(0.0);
        }
        let mut evidence = 0.0;
        for y in 0..=h {
            let mut pred = top;
            let mut score = previous[top] - 6.0 - (crossing[y] - crossing[top]).abs();
            for k in y.saturating_sub(5)..=(y + 5).min(h) {
                let candidate = previous[k] - 0.27 * y.abs_diff(k) as f32;
                if candidate > score { (score, pred) = (candidate, k); }
            }
            from[x * (h + 1) + y] = pred;
            let step = if y == h { 0.65 } else if y == 0 { 0.16 } else { edges.at(x, y) * 2.5 };
            // A reflection can briefly follow a star near the horizon.
            // A single track should not force a cut through an entire
            // stationary shoreline. Keep its centre and flag the conflict.
            let penalty = if y < depth[x] {
                if y < h && edges.at(x, y) > 0.6 { 3.0 } else { 18.0 }
            } else if y < cover[x] { 0.6 } else { 0.0 };
            next[y] = score + evidence + step - penalty;
            if y < h {
                let vote = motion.data[view.index(x, y)];
                evidence += 0.025 * vote.clamp(-1.0, 1.0) * (160.0 / h as f32).min(1.0);
                if y >= 2 {
                    let still = edges.at(x, y - 2);
                    evidence -= 0.32 * still * still * (150.0 / h as f32).min(1.0);
                }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fixed_gradient_is_not_stationary_detail() {
        let mut sample = Samples::new(240, 160);
        for i in 0..5 {
            let mut plane = Plane::new(120, 80);
            for (p, value) in plane.data.iter_mut().enumerate() {
                *value = 40. * (p % 120) as f32;
            }
            plane.data[20 * 120 + 50] += 3000.;
            plane.data[40 * 120 + 60 + i * 5] += 3000.;
            sample.pictures.push((i, plane));
        }
        let transforms = [-20., -10., 0., 10., 20.].map(|x| Some(Homography::similarity(1., 0., x, 0.)));
        let motion = sample.motion(&transforms);
        assert_eq!(motion.at(60, 60), 0.);
        assert!(motion.at(50, 20) < -0.5);
        assert!(motion.at(70, 40) > 0.5);
    }

    #[test]
    fn a_gap_reaches_the_lower_edge_only_if_the_sky_continues() {
        let view = View::new(8, 40, 1);
        let mut edges = Plane::new(8, 40);
        edges.data[view.index(3, 30)] = 1.0;
        let mut hue = Plane::new(8, 40);
        let mut guide = Plane::new(8, 40);
        guide.data.fill(1000.);
        for surface in [200., 2500.] {
            guide.data[8 * 30..].fill(surface);
            guide.data[8 * 18..8 * 30].fill(1000.);
            guide.data[8 * 18..8 * 20].fill(100.);
            assert_eq!(below_twigs(view, 3, 18, &guide, &hue, &edges), 30);
            guide.data[8 * 18..8 * 30].fill(surface);
            assert_eq!(below_twigs(view, 3, 18, &guide, &hue, &edges), 18);
        }
        guide.data.fill(1000.);
        hue.data[8 * 18..].fill(-0.2);
        assert_eq!(below_twigs(view, 3, 18, &guide, &hue, &edges), 18);
    }

    #[test]
    fn tracks_keep_faint_stars_but_not_stationary_lights() {
        let star = |x| Star { x, y: 30., flux: 50., peak: 12., fwhm: 3., elongation: 1. };
        let images = [[star(10.), star(76.)], [star(10.), star(80.)], [star(10.), star(84.)]];
        let shifts = [-4., 0., 4.].map(|x| Some(Homography::similarity(1., 0., x, 0.)));
        let matched = align::tracks(&images.each_ref().map(|list| list.as_slice()), &shifts, 2.);
        assert_eq!(matched, vec![star(80.)]);
    }

    #[test]
    fn large_blank_regions_need_review_but_a_proven_ridge_supports_plain_ground() {
        let view = View::new(100, 80, 1);
        let mut edges = Plane::new(100, 80);
        let depth = vec![35; 100];
        assert!(unsupported(view, &depth, &[80; 100], &edges));
        assert!(unsupported(view, &depth, &[40; 100], &edges));
        edges.data[4000..4100].fill(1.0);
        assert!(!unsupported(view, &depth, &[40; 100], &edges));
        assert!(!unsupported(view, &[75; 100], &[80; 100], &edges));
    }
}
