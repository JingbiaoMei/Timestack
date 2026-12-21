//! Finding stars: remove the sky background, find peaks above the local noise, and measure each
//! one's centre, brightness and shape.

use rayon::prelude::*;

use crate::image::{Plane, Rgb};

/// A star found by [`detect`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Star {
    /// Centre of light, in the plane's pixel coordinates ((0, 0) is the centre of the first pixel).
    pub x: f64,
    pub y: f64,
    /// Sum of the background-subtracted values around the star.
    pub flux: f32,
    /// Highest background-subtracted value.
    pub peak: f32,
    /// Full width at half maximum, in pixels, from the second moments.
    pub fwhm: f32,
    /// Long axis over short axis: 1 for a round star, more for a trail or two stars together.
    pub elongation: f32,
}

#[derive(Clone, Debug)]
pub struct Params {
    /// Detection threshold, in standard deviations of the (smoothed) local noise.
    pub threshold: f32,
    /// Side of the square tiles the background and noise are measured in.
    pub tile: usize,
    /// Half the side of the window a star is measured in.
    pub radius: usize,
    /// A peak pixel holding more than this share of the light in its 3x3 square is a hot pixel.
    pub max_sharpness: f32,
    /// A peak more elongated than this many times the typical star is a trail (satellite, plane) or
    /// two stars together. Relative, because long exposures trail every star a little.
    pub max_relative_elongation: f32,
    /// The brightest this many are kept.
    pub max_stars: usize,
}

impl Default for Params {
    fn default() -> Self {
        Self { threshold: 5.0, tile: 64, radius: 3, max_sharpness: 0.6, max_relative_elongation: 1.8, max_stars: 500 }
    }
}

/// Luminance, (R + 2G + B) / 4, averaged over `bin` x `bin` pixels (a partial block at the right or
/// bottom edge is dropped). A star at (x, y) here is at (bin x + (bin - 1) / 2, ...) in `img`.
pub fn luminance(img: &Rgb<u16>, bin: usize) -> Plane<f32> {
    assert!(bin >= 1);
    let (w, h) = (img.width / bin, img.height / bin);
    let mut out = Plane::new(w, h);
    let scale = 1.0 / (4 * bin * bin) as f32;
    out.data.par_chunks_mut(w.max(1)).enumerate().for_each(|(y, row)| {
        for (x, o) in row.iter_mut().enumerate() {
            let mut sum = 0u32;
            for yy in y * bin..(y + 1) * bin {
                let src = &img.row(yy)[x * bin * 3..(x + 1) * bin * 3];
                for px in src.chunks_exact(3) {
                    sum += px[0] as u32 + 2 * px[1] as u32 + px[2] as u32;
                }
            }
            *o = sum as f32 * scale;
        }
    });
    out
}

/// Position in the full image of a star found on a plane binned by `bin`.
pub fn unbin(star: &Star, bin: usize) -> Star {
    let (b, off) = (bin as f64, (bin as f64 - 1.0) / 2.0);
    Star { x: star.x * b + off, y: star.y * b + off, fwhm: star.fwhm * bin as f32, ..*star }
}

fn median(values: &mut [f32]) -> f32 {
    let mid = values.len() / 2;
    *values.select_nth_unstable_by(mid, f32::total_cmp).1
}

/// Per-tile medians of `plane`, and the tile grid size.
fn tile_medians(plane: &Plane<f32>, tile: usize, of: impl Fn(f32, usize) -> f32 + Sync) -> (Vec<f32>, usize, usize) {
    let (tw, th) = (plane.width.div_ceil(tile), plane.height.div_ceil(tile));
    let values = (0..tw * th)
        .into_par_iter()
        .map(|t| {
            let (tx, ty) = (t % tw, t / tw);
            let mut v = Vec::with_capacity(tile * tile);
            for y in ty * tile..((ty + 1) * tile).min(plane.height) {
                let row = &plane.data[y * plane.width..][..plane.width];
                v.extend(row[tx * tile..((tx + 1) * tile).min(plane.width)].iter().map(|&s| of(s, t)));
            }
            median(&mut v)
        })
        .collect();
    (values, tw, th)
}

/// Finds stars in `plane` (for example from [`luminance`]), brightest first.
pub fn detect(plane: &Plane<f32>, p: &Params) -> Vec<Star> {
    let (w, h) = (plane.width, plane.height);
    let r = p.radius;
    if w < 2 * r + 3 || h < 2 * r + 3 {
        return Vec::new();
    }
    let tile = p.tile.max(8);

    // The background: a median per tile, interpolated between tile centres.
    let (bg, tw, th) = tile_medians(plane, tile, |s, _| s);
    let background = |x: usize, y: usize| -> f32 {
        let gx = ((x as f32 + 0.5) / tile as f32 - 0.5).clamp(0.0, (tw - 1) as f32);
        let gy = ((y as f32 + 0.5) / tile as f32 - 0.5).clamp(0.0, (th - 1) as f32);
        let (x0, y0) = (gx as usize, gy as usize);
        let (x1, y1) = ((x0 + 1).min(tw - 1), (y0 + 1).min(th - 1));
        let (fx, fy) = (gx - x0 as f32, gy - y0 as f32);
        let top = bg[y0 * tw + x0] * (1.0 - fx) + bg[y0 * tw + x1] * fx;
        let bottom = bg[y1 * tw + x0] * (1.0 - fx) + bg[y1 * tw + x1] * fx;
        top * (1.0 - fy) + bottom * fy
    };
    let mut residual = Plane::<f32>::new(w, h);
    residual.data.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        for (x, o) in row.iter_mut().enumerate() {
            *o = plane.data[y * w + x] - background(x, y);
        }
    });

    // Light smoothing ([1 2 1] / 4 each way) lifts stars above single-pixel noise.
    let mut across = Plane::<f32>::new(w, h);
    across.data.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        let src = &residual.data[y * w..][..w];
        for x in 0..w {
            let (l, rr) = (src[x.saturating_sub(1)], src[(x + 1).min(w - 1)]);
            row[x] = 0.25 * l + 0.5 * src[x] + 0.25 * rr;
        }
    });
    let mut smooth = Plane::<f32>::new(w, h);
    smooth.data.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        let (up, mid, down) = (&across.data[y.saturating_sub(1) * w..][..w], &across.data[y * w..][..w], &across.data[(y + 1).min(h - 1) * w..][..w]);
        for x in 0..w {
            row[x] = 0.25 * up[x] + 0.5 * mid[x] + 0.25 * down[x];
        }
    });
    drop(across);

    // The noise per tile: 1.4826 times the median absolute deviation of the smoothed residual.
    let (centre, _, _) = tile_medians(&smooth, tile, |s, _| s);
    let (mad, _, _) = tile_medians(&smooth, tile, |s, t| (s - centre[t]).abs());
    let sigma: Vec<f32> = mad.iter().map(|m| (1.4826 * m).max(1e-6)).collect();

    // Peaks: above the threshold, and the highest in their 5x5 neighbourhood (on a flat top, the
    // first in reading order).
    let mut stars: Vec<Star> = (r..h - r)
        .into_par_iter()
        .flat_map_iter(|y| {
            let (smooth, residual, sigma) = (&smooth, &residual, &sigma);
            (r..w - r).filter_map(move |x| {
                let s = smooth.data[y * w + x];
                let t = (y / tile) * tw + x / tile;
                if s <= p.threshold * sigma[t] {
                    return None;
                }
                for dy in -2i64..=2 {
                    for dx in -2i64..=2 {
                        if dx == 0 && dy == 0 {
                            continue;
                        }
                        let (xx, yy) = (x as i64 + dx, y as i64 + dy);
                        if xx < 0 || yy < 0 || xx >= w as i64 || yy >= h as i64 {
                            continue;
                        }
                        let n = smooth.data[yy as usize * w + xx as usize];
                        let earlier = dy < 0 || (dy == 0 && dx < 0);
                        if n > s || (earlier && n == s) {
                            return None;
                        }
                    }
                }
                // [1 2 1] smoothing both ways keeps 0.375 of white noise.
                measure(residual, x, y, r, sigma[t] / 0.375).filter(|m| m.sharpness <= p.max_sharpness).map(|m| m.star)
            })
        })
        .collect();
    if !stars.is_empty() {
        let mut e: Vec<f32> = stars.iter().map(|s| s.elongation).collect();
        let typical = median(&mut e);
        stars.retain(|s| s.elongation <= p.max_relative_elongation * typical);
    }
    stars.sort_by(|a, b| b.flux.total_cmp(&a.flux));
    stars.truncate(p.max_stars);
    stars
}

struct Measured {
    star: Star,
    /// The brightest pixel's share of the light in the 3x3 square around it.
    sharpness: f32,
}

/// Centre of light and second moments in a (2r + 1)-pixel square, weighting each pixel by how far
/// it rises above one standard deviation of the noise (`noise`), so noise around a faint star
/// does not widen it.
fn measure(residual: &Plane<f32>, cx: usize, cy: usize, r: usize, noise: f32) -> Option<Measured> {
    let w = residual.width;
    let at = |x: usize, y: usize| residual.data[y * w + x];
    let (mut sum, mut sx, mut sy, mut peak, mut flux) = (0f64, 0f64, 0f64, f32::MIN, 0f64);
    let (mut px, mut py) = (cx, cy);
    for y in cy - r..=cy + r {
        for x in cx - r..=cx + r {
            let v = at(x, y);
            flux += v.max(0.0) as f64;
            if v > peak && x.abs_diff(cx) <= 1 && y.abs_diff(cy) <= 1 {
                (peak, px, py) = (v, x, y);
            }
            let wgt = (v - noise) as f64;
            if wgt > 0.0 {
                sum += wgt;
                sx += wgt * x as f64;
                sy += wgt * y as f64;
            }
        }
    }
    if sum <= 0.0 {
        return None;
    }
    let (mx, my) = (sx / sum, sy / sum);
    let (mut xx, mut yy, mut xy) = (0f64, 0f64, 0f64);
    for y in cy - r..=cy + r {
        for x in cx - r..=cx + r {
            let wgt = (at(x, y) - noise) as f64;
            if wgt > 0.0 {
                let (dx, dy) = (x as f64 - mx, y as f64 - my);
                xx += wgt * dx * dx;
                yy += wgt * dy * dy;
                xy += wgt * dx * dy;
            }
        }
    }
    let (xx, yy, xy) = (xx / sum, yy / sum, xy / sum);
    // Eigenvalues of the second-moment matrix: the spread along the long and short axes.
    let half = (xx + yy) / 2.0;
    let d = (((xx - yy) / 2.0).powi(2) + xy * xy).sqrt();
    let (long, short) = (half + d, (half - d).max(1e-9));
    let square: f32 = (py - 1..=py + 1).flat_map(|y| (px - 1..=px + 1).map(move |x| (x, y))).map(|(x, y)| at(x, y)).sum();
    Some(Measured {
        star: Star {
            x: mx,
            y: my,
            flux: flux as f32,
            peak,
            fwhm: (2.3548 * half.max(0.0).sqrt()) as f32,
            elongation: (long / short).sqrt() as f32,
        },
        sharpness: if square > 0.0 { peak / square } else { 1.0 },
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A small, repeatable random number generator for the tests (xorshift64*).
    pub(crate) struct Rng(pub u64);

    impl Rng {
        pub(crate) fn next(&mut self) -> f64 {
            self.0 ^= self.0 >> 12;
            self.0 ^= self.0 << 25;
            self.0 ^= self.0 >> 27;
            (self.0.wrapping_mul(0x2545F4914F6CDD1D) >> 11) as f64 / (1u64 << 53) as f64
        }

        pub(crate) fn normal(&mut self) -> f64 {
            let (u, v) = (self.next().max(1e-12), self.next());
            (-2.0 * u.ln()).sqrt() * (2.0 * std::f64::consts::PI * v).cos()
        }
    }

    /// Adds a round Gaussian star of the given total light, centred at (x, y).
    pub(crate) fn add_star(plane: &mut Plane<f32>, x: f64, y: f64, light: f64, sigma: f64) {
        let reach = (4.0 * sigma).ceil() as i64;
        let norm = light / (2.0 * std::f64::consts::PI * sigma * sigma);
        for yy in (y as i64 - reach).max(0)..=(y as i64 + reach).min(plane.height as i64 - 1) {
            for xx in (x as i64 - reach).max(0)..=(x as i64 + reach).min(plane.width as i64 - 1) {
                let d2 = (xx as f64 - x).powi(2) + (yy as f64 - y).powi(2);
                plane.data[yy as usize * plane.width + xx as usize] += (norm * (-d2 / (2.0 * sigma * sigma)).exp()) as f32;
            }
        }
    }

    /// A sky with a gradient, noise and `n` stars spaced at least 12 pixels apart.
    fn sky(n: usize, rng: &mut Rng) -> (Plane<f32>, Vec<(f64, f64, f64)>) {
        let (w, h) = (480, 320);
        let mut plane = Plane::new(w, h);
        for y in 0..h {
            for x in 0..w {
                plane.data[y * w + x] = (200.0 + 0.1 * x as f64 + 0.05 * y as f64 + 4.0 * rng.normal()) as f32;
            }
        }
        let mut truth: Vec<(f64, f64, f64)> = Vec::new();
        while truth.len() < n {
            let (x, y) = (10.0 + rng.next() * (w as f64 - 20.0), 10.0 + rng.next() * (h as f64 - 20.0));
            if truth.iter().all(|&(a, b, _)| (a - x).powi(2) + (b - y).powi(2) > 144.0) {
                let light = 400.0 + 20000.0 * rng.next().powi(2);
                add_star(&mut plane, x, y, light, 1.1);
                truth.push((x, y, light));
            }
        }
        (plane, truth)
    }

    #[test]
    fn finds_stars_where_they_are() {
        let mut rng = Rng(7);
        let (plane, truth) = sky(40, &mut rng);
        let stars = detect(&plane, &Params { tile: 32, ..Params::default() });
        let mut found = 0;
        for &(x, y, light) in &truth {
            let best = stars.iter().map(|s| ((s.x - x).powi(2) + (s.y - y).powi(2)).sqrt()).fold(f64::MAX, f64::min);
            if best < 0.5 {
                found += 1;
                let tol = if light > 4000.0 { 0.05 } else { 0.25 };
                assert!(best < tol, "star of light {light:.0} at ({x:.2}, {y:.2}) found {best:.3} px away");
            }
        }
        assert!(found >= 38, "found {found} of 40");
        assert!(stars.len() <= 42, "{} detections, so some are noise", stars.len());
        assert!(stars.windows(2).all(|p| p[0].flux >= p[1].flux), "brightest first");
        let fwhm = stars[0].fwhm;
        assert!((fwhm - 2.59).abs() < 0.5, "FWHM {fwhm} for a sigma of 1.1 px");
    }

    #[test]
    fn hot_pixels_and_trails_are_not_stars() {
        let mut rng = Rng(11);
        let (mut plane, _) = sky(10, &mut rng);
        let w = plane.width;
        let hot = [(50usize, 40usize), (300, 250), (420, 100)];
        for &(x, y) in &hot {
            plane.data[y * w + x] += 3000.0;
        }
        // A satellite: a streak 12 pixels long.
        for i in 0..12 {
            add_star(&mut plane, 200.0 + i as f64, 60.0 + 0.3 * i as f64, 3000.0, 0.9);
        }
        let stars = detect(&plane, &Params { tile: 32, ..Params::default() });
        for &(x, y) in &hot {
            assert!(stars.iter().all(|s| (s.x - x as f64).abs() > 1.0 || (s.y - y as f64).abs() > 1.0), "hot pixel at {x},{y} kept");
        }
        assert!(stars.iter().all(|s| !((195.0..215.0).contains(&s.x) && (55.0..68.0).contains(&s.y))), "streak kept");
    }

    #[test]
    fn luminance_bins_and_weights_green() {
        let mut img = Rgb::<u16>::new(4, 2);
        for (i, px) in img.data.chunks_exact_mut(3).enumerate() {
            px.copy_from_slice(&[400, 800 + i as u16 * 4, 1200]);
        }
        let one = luminance(&img, 1);
        assert_eq!((one.width, one.height), (4, 2));
        assert_eq!(one.at(1, 0), (400.0 + 2.0 * 804.0 + 1200.0) / 4.0);
        let two = luminance(&img, 2);
        assert_eq!((two.width, two.height), (2, 1));
        // Pixels 0, 1, 4, 5: green 800, 804, 816, 820.
        assert_eq!(two.at(0, 0), (400.0 + 2.0 * 810.0 + 1200.0) / 4.0);
        let s = unbin(&Star { x: 3.0, y: 1.0, flux: 1.0, peak: 1.0, fwhm: 2.0, elongation: 1.0 }, 2);
        assert_eq!((s.x, s.y, s.fwhm), (6.5, 2.5, 4.0));
    }
}
