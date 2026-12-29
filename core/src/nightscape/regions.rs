//! Two-dimensional foregrounds. A tree can have many transitions between
//! sky and ground in one column. A near ridge can hide a much fainter one.

use super::{Plane, Rgb, View};
use rayon::prelude::*;

/// Connected components of a four-neighbour grid. Only keep large regions.
/// A small, isolated patch of detail in the sky is often a group of stars.
fn retain(labels: &mut [u8], w: usize, target: u8, min: usize, mut accept: impl FnMut(&[usize]) -> bool) {
    let n = labels.len();
    let mut group = Vec::new();
    for start in 0..n {
        if labels[start] != target { continue; }
        group.clear();
        group.push(start);
        labels[start] = 2;
        let mut i = 0;
        while i < group.len() {
            let at = group[i];
            i += 1;
            let mut add = |p: usize| {
                if labels[p] == target {
                    labels[p] = 2;
                    group.push(p);
                }
            };
            if at >= w { add(at - w); }
            if at + w < n { add(at + w); }
            if at % w != 0 { add(at - 1); }
            if at % w != w - 1 { add(at + 1); }
        }
        if group.len() < min || !accept(&group) {
            for &p in &group { labels[p] = 1 - target; }
        }
    }
    for p in labels { if *p == 2 { *p = target; } }
}

fn average(values: &[f32], w: usize, radius: usize) -> Vec<f32> {
    let h = values.len() / w;
    let mut horizontal = vec![0.0; w * h];
    horizontal.par_chunks_mut(w).zip(values.par_chunks(w)).for_each(|(row, src)| {
        let mut sum = src[..radius].iter().sum::<f32>();
        for x in 0..w {
            if x + radius < w { sum += src[x + radius]; }
            if x > radius { sum -= src[x - radius - 1]; }
            row[x] = sum / ((x + radius + 1).min(w) - x.saturating_sub(radius)) as f32;
        }
    });
    let mut out = vec![0.0; w * h];
    out.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        let top = y.saturating_sub(radius);
        let end = (y + radius + 1).min(h);
        for j in top..end {
            for (p, v) in row.iter_mut().zip(&horizontal[j * w..]) { *p += v; }
        }
        for p in row { *p /= (end - top) as f32; }
    });
    out
}

/// Where a rough foreground extends across the foot of the picture, follow
/// its connected texture instead of cutting along the strongest single edge.
/// Cap the contribution of a single star. Glow changes too slowly to count.
pub(super) fn textured(guide: &Plane<f32>, view: View, ground: &Rgb<u16>, b: usize) -> Option<(Plane<u8>, bool)> {
    let (w, h) = (view.w, view.h);
    // A 21-bin patch must fit inside a region. On small pictures it
    // straddles both sides of a tree, closing even wide gaps in the crown.
    if w.min(h) < 21 * 20 { return None; }
    let light: Vec<_> = (0..w * h).into_par_iter().map(|p| guide.data[view.index(p % w, p / w)]).collect();
    let mut detail = average(&light, w, 2);
    for (d, v) in detail.iter_mut().zip(&light) { *d = ((*v - *d).abs() / (*v + 60.0)).min(0.09); }
    let texture = average(&detail, w, 3);
    let rough = |slice: &[f32]| slice.iter().filter(|&&v| v > 0.035).count();
    let band = (h / 4) * w;
    // Separate continuous texture from read noise or a few narrow
    // outlines. It must remain distinct over an area wider than a twig.
    let broad = average(&texture, w, 10);
    if broad.iter().filter(|&&v| v > 0.050).count() < w * h / 50
        || texture[..band].iter().filter(|&&v| v < 0.014).count() < band * 4 / 5 { return None; }
    let bottom = rough(&texture[w * h - band..]);
    if bottom < band / 6 || bottom < rough(&texture[..band]) * 4 { return None; }
    let mut labels: Vec<_> = texture.iter().map(|&v| (v > 0.025) as u8).collect();
    retain(&mut labels, w, 1, (w * h / 1000).max(64), |_| true);
    if labels[w * h - band..].iter().map(|&v| v as usize).sum::<usize>() < band / 6 { return None; }

    let full = View::new(ground.width, ground.height, view.turn);
    let tint = |i: usize| {
        let px = &ground.data[3 * full.index((i % w) * b + b / 2, (i / w) * b + b / 2)..];
        (px[0] as f32 - px[2] as f32) / (px[0] as f32 + px[2] as f32 + 240.0)
    };
    // A cold lamp can give smooth ground exactly the tint of the sky.
    // Components touching the top are visited first. Learn the light
    // above each gap and the range of glow at the same height.
    let top = (0..band).step_by(7).map(tint).sum::<f32>() / band.div_ceil(7) as f32;
    let mut above = vec![0; w];
    let mut rows = vec![(0.0, 0usize); h];
    let mut disputed = false;
    retain(&mut labels, w, 0, (w * h / 8000).max(24), |group| {
        if group[0] < w {
            for &i in group {
                above[i % w] = above[i % w].max(i);
                rows[i / w].0 += light[i];
                rows[i / w].1 += 1;
            }
            return true;
        }
        let colour = group.iter().map(|&i| tint(i)).sum::<f32>() / group.len() as f32;
        if (colour - top).abs() >= 0.14 { return false; }
        let mut agrees = 0;
        for &i in group {
            let at = above[i % w];
            let (sum, count) = rows[i / w];
            let side = sum / count.max(1) as f32;
            let sky = if at > 0 { light[at] } else { side };
            if light[i] >= 0.75 * sky && light[i] <= 1.25 * sky.max(side) { agrees += 1; }
        }
        let gap = agrees * 2 > group.len();
        disputed |= !gap;
        gap
    });
    let mut mask = Plane::new(ground.width, ground.height);
    for y in 0..h {
        for x in 0..w {
            let p = y * w + x;
            let mut sky = [0.0; 81];
            let mut n = 0;
            let end = |i, n, size| if i + 1 == n { size } else { (i + 1) * b };
            if labels[p] == 0 {
                for v in y * b..end(y, h, full.h) {
                    for u in x * b..end(x, w, full.w) { mask.data[full.index(u, v)] = 255; }
                }
                continue;
            }
            let mut hue = 0.0;
            for j in y.saturating_sub(4)..(y + 5).min(h) {
                for i in x.saturating_sub(4)..(x + 5).min(w) {
                    if labels[j * w + i] == 0 {
                        sky[n] = light[j * w + i];
                        n += 1;
                        hue += tint(j * w + i);
                    }
                }
            }
            if n < 3 { continue; }
            hue /= n as f32;
            let expected = *sky[..n].select_nth_unstable_by(n / 2, f32::total_cmp).1;
            for v in y * b..end(y, h, full.h) {
                for u in x * b..end(x, w, full.w) {
                    let i = full.index(u, v);
                    let rgb = &ground.data[3 * i..];
                    let value = (rgb[0] as f32 + 2.0 * rgb[1] as f32 + rgb[2] as f32) * 0.25;
                    let tint = (rgb[0] as f32 - rgb[2] as f32) / (rgb[0] as f32 + rgb[2] as f32 + 240.0);
                    if expected > 0.0 && (value - expected).abs() < 0.085 * expected && (tint - hue).abs() < 0.060 {
                        mask.data[i] = 255;
                    }
                }
            }
        }
    }
    let ragged = smooth(&mut mask);
    Some((mask, disputed || ragged))
}

/// A solid 2 by 2 patch on either side of the border distinguishes
/// a corner from an isolated pixel or a one-pixel thread.
fn supported(mask: &Plane<u8>, x: usize, y: usize) -> bool {
    let w = mask.width;
    let left = x.saturating_sub(1);
    let right = (x + 1).min(w - 1);
    let same = |i, j| mask.data[j * w + i] == mask.data[y * w + x];
    let row = |j| same(x, j) && ((same(left, y) && same(left, j)) || (same(right, y) && same(right, j)));
    row(y.saturating_sub(1)) || row((y + 1).min(mask.height - 1))
}

/// Count the doubtful samples before smoothing, so a noisy decision
/// still prompts a check. Only vote at an existing transition. Let
/// solid patches decide, so a noisy thread cannot vote itself wider.
fn smooth(mask: &mut Plane<u8>) -> bool {
    let (w, h) = (mask.width, mask.height);
    let original = mask.clone();
    let mut border = 0;
    let mut thin = 0;
    for y in 2..h - 2 {
        for x in 2..w - 2 {
            let i = y * w + x;
            let src = &original.data;
            let v = src[i];
            if src[i - 1] == v && src[i + 1] == v && src[i - w] == v && src[i + w] == v { continue; }
            border += 1;
            thin += (!supported(&original, x, y)) as usize;
            let mut votes = 0i32;
            for j in y - 2..=y + 2 {
                for k in x - 2..=x + 2 {
                    if supported(&original, k, j) {
                        votes += if original.at(k, j) == 0 { -1 } else { 1 };
                    }
                }
            }
            mask.data[i] = if votes > 0 { 255 } else { 0 };
        }
    }
    // A majority can leave a narrow thread. Removing unsupported
    // pixels in place cannot break an existing solid patch.
    for target in [255, 0] {
        for y in 0..h {
            for x in 0..w {
                let i = y * w + x;
                if mask.data[i] == target && !supported(mask, x, y) {
                    mask.data[i] = 255 - target;
                }
            }
        }
    }
    thin * 10 > border
}

#[cfg(test)]
#[path = "cold.rs"]
mod cold;

/// A much darker ridge can win the first cut even with a distinct mountain
/// above it. Search above the cut for a second, nearly continuous step. Cap
/// the reward for contrast so a few bright stars cannot outweigh a ridge.
pub(super) fn distant(view: View, guide: &Plane<f32>, depth: &[usize], path: &mut [usize]) -> bool {
    let (w, h) = (view.w, view.h);
    if h < 36 || w < 36 || path.iter().all(|&y| y == h) { return false; }
    let mut faint = false;
    let mut prev = vec![0.0f32; h];
    let mut next = prev.clone();
    let mut from = vec![0i8; h * w];
    let mut strength = vec![0.0f32; h * w];
    for x in 0..w {
        let v = |y| guide.data[view.index(x, y)];
        for y in 6..path[x].saturating_sub(5) {
            let a = v(y - 1) + v(y - 2) + v(y - 3);
            let b = v(y) + v(y + 1) + v(y + 2);
            if a <= b { continue; }
            let above = v(y - 4) + v(y - 5) + v(y - 6);
            let below = v(y + 3) + v(y + 4) + v(y + 5);
            // Reject smooth slopes, short peaks and the edge of a twig.
            let step = (a - b).min(above - below) - 0.6 * ((above - a).abs() + (below - b).abs());
            let centre = v(y - 1) - v(y);
            strength[x * h + y] = (step.min(centre * 5.0) / (a + 60.0)).max(0.0);
        }
    }
    for _ in 0..2 {
        prev.fill(0.0);
        for x in 0..w {
            for y in 0..h {
                let mut best = prev[y];
                let mut offset = 0;
                for k in y.saturating_sub(2)..=(y + 2).min(h - 1) {
                    let cost = prev[k] - 0.13 * y.abs_diff(k) as f32;
                    if cost > best {
                        best = cost;
                        offset = (k as isize - y as isize) as i8;
                    }
                }
                let s = if y + 5 < path[x] { strength[x * h + y] } else { 0.0 };
                next[y] = best + (s / 0.075).min(1.0) - if y + 2 < depth[x] { 0.7 } else { 0.0 };
                from[x * h + y] = offset;
            }
            std::mem::swap(&mut prev, &mut next);
        }
        let mut y = (0..h).max_by(|&a, &b| prev[a].total_cmp(&prev[b])).unwrap();
        let mut line = vec![0; w];
        let mut supported = 0;
        let mut clear = 0;
        let mut conflicts = 0;
        for x in (0..w).rev() {
            line[x] = y;
            if y + 5 < path[x] {
                supported += (strength[x * h + y] > 0.024) as usize;
                clear += (strength[x * h + y] > 0.055) as usize;
            }
            conflicts += (y + 2 < depth[x]) as usize;
            y = (y as isize + from[x * h + y] as isize) as usize;
        }
        if supported * 3 < w || conflicts * 20 > w { break; }
        faint |= clear * 2 < w;
        if clear * 2 < w { break; }
        for (y, ridge) in path.iter_mut().zip(line) { *y = (*y).min(ridge); }
    }
    faint
}

/// A bright canopy has many crossings of the same colour boundary. Look
/// through the gaps to the last run of sky before the ground. A single
/// pale wall, roof or snow cap does not make these repeated crossings.
pub(super) fn canopy(small: View, guide: &Plane<f32>, hue: &Plane<f32>, path: &mut [usize]) -> Option<(f32, f32)> {
    let (w, h) = (small.w, small.h);
    if w < 32 || h < 32 { return None; }
    let typical = |p: &Plane<f32>| {
        let mut v: Vec<_> = (0..w * h / 3).step_by(7).map(|k| p.data[small.index(k % w, k / w)]).collect();
        let mid = v.len() / 2;
        *v.select_nth_unstable_by(mid, f32::total_cmp).1
    };
    let tint = typical(hue);
    let level = typical(guide);
    let mut through = vec![0; w];
    let mut tangled = 0;
    for x in 0..w {
        let mut changes = 0;
        let mut bright = 0;
        let mut clear = 0;
        for y in 0..h {
            let i = small.index(x, y);
            let d = (hue.data[i] - tint).abs();
            let v = guide.data[i];
            if d > 0.30 && v > 1.65 * level {
                bright += 1;
            } else if d < 0.11 && v > 0.60 * level && v < 2.0 * level {
                if bright > 0 && bright <= 2 { changes += 1; }
                bright = 0;
                clear = y + 1;
            }
        }
        through[x] = clear;
        if changes >= 3 { tangled += 1; }
    }
    if tangled * 30 < w { return None; }
    for x in 0..w {
        let mut group = through[x.saturating_sub(12)..(x + 13).min(w)].to_vec();
        let q = group.len() * 3 / 4;
        let end = *group.select_nth_unstable(q).1;
        if end > path[x] + 4 { path[x] = end; }
    }
    Some((level, tint))
}

#[test]
fn textured_ground_can_have_a_bright_tree_with_dark_sky_between_its_branches() {
    // At this scale a texture measurement fits inside the crown. The
    // opening either side of the trunk shares the colour of the sky.
    let (w, h) = (1440, 960);
    let mut image = Rgb::new(w, h);
    let mut truth = vec![false; w * h];
    let mut state = 17u32;
    for (i, p) in image.data.chunks_exact_mut(3).enumerate() {
        let (x, y) = ((i % w) as i32, (i / w) as i32);
        let side = (x - 930 + y / 12).abs();
        let limb = y > 94 && (side < 14 || (side < 280 && y + side / 2 < 700
            && y + side / 2 > 206 && (y + side / 2) % 93 < 6));
        let crown = (x - 260).pow(2) + (y - 645).pow(2) < 144 * 144;
        state = state.wrapping_mul(1664525).wrapping_add(1013904223);
        let noise = (state >> 24) as u16;
        let ground = limb || crown || y >= 740;
        truth[i] = ground;
        let v = 500 + 7 * noise;
        let rgb = if !ground {
            [1100 + noise / 16, 1400 + noise / 16, 1600 + noise / 16]
        } else if limb || crown {
            [5 * v, 3 * v, v]
        } else {
            [v / 2, v / 3, v / 4]
        };
        p.copy_from_slice(&rgb);
    }
    let guide = crate::stars::luminance(&image, 2);
    let (mask, _) = textured(&guide, View::new(w / 2, h / 2, 1), &image, 2).unwrap();
    let wrong = truth.iter().zip(&mask.data).filter(|(g, v)| **g != (**v == 0)).count();
    assert!(wrong * 100 < w * h, "{wrong} wrong");
    assert_eq!(mask.at(990, 470), 255);
    assert_eq!(mask.at(885, 540), 0);
}
