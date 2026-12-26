//! Matching the stars of two frames and finding the transform between them.
//!
//! The approach of astroalign (Beroiz, Cabral and Sanchez, 2020): each star and two of its nearest
//! neighbours make a triangle, and a triangle's shape (the ratios of its sides) does not change
//! when the sky turns or shifts. Triangles of the same shape in both frames suggest matches;
//! RANSAC keeps the suggestion most stars agree with; then a homography is fitted to every star
//! that matches it. Lights on the ground do not move with the sky, so they drop out as outliers.

use std::collections::{HashMap, HashSet};

use crate::geometry::{Homography, Point, fit_homography, fit_similarity};
use crate::stars::Star;

#[derive(Clone, Debug)]
pub struct Params {
    /// This many stars of each frame make the triangles: the brightest in each cell of a grid
    /// over the frame, so that bright lights in one part (a town, the ground) cannot crowd out the
    /// sky.
    pub triangle_stars: usize,
    /// If that finds no transform, the match is tried again with this many. After a big jump (the
    /// sky turned a few degrees, say after a gap in the sequence) the brightest star of a cell is
    /// often a different star in each frame, and more stars give more triangles both frames share.
    pub retry_triangle_stars: usize,
    /// Each of them makes triangles with this many nearest neighbours.
    pub neighbours: usize,
    /// Triangles match when both side ratios differ by less than this.
    pub shape_tolerance: f64,
    /// A star is paired with the one within this many pixels of where a guess puts it.
    pub tolerance: f64,
    /// A pair fits the finished transform when it lies within this many pixels. Transforms are
    /// scored by how many pairs fit this closely, so a compromise between two motions (the sky
    /// and still lights on the ground) loses to the sky's own.
    pub fit: f64,
    /// Fewer matched stars than this is a failure.
    pub min_matches: usize,
    /// So is matching fewer than this fraction of the stars of the frame with fewer. A homography
    /// fitted to a few chance pairs can match ten to forty stars of 500 and be hundreds of pixels
    /// wrong; a real match finds most of the sky's stars.
    pub min_match_fraction: f64,
    /// Frames from one camera and lens keep their scale: a guess scaling by more than this (as a
    /// fraction) is wrong.
    pub max_scale_change: f64,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            triangle_stars: 100,
            retry_triangle_stars: 300,
            neighbours: 5,
            shape_tolerance: 0.01,
            tolerance: 5.0,
            fit: 2.0,
            min_matches: 8,
            min_match_fraction: 0.2,
            max_scale_change: 0.03,
        }
    }
}

/// How a frame lines up with the reference.
#[derive(Clone, Debug)]
pub struct Alignment {
    /// Maps a position in the reference to the same sky in the frame.
    pub transform: Homography,
    /// Stars matched between the two (within [`Params::fit`]).
    pub matches: usize,
    /// Root-mean-square distance, in pixels, between matched stars and where the transform puts them.
    pub rms: f64,
}

struct Triangle {
    /// Corners, ordered by the side opposite them: shortest, middle, longest.
    corners: [usize; 3],
    /// Longest over middle side, middle over shortest.
    shape: [f64; 2],
}

fn distance(a: Point, b: Point) -> f64 {
    ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt()
}

/// Up to `n` of `points` (brightest first), spread over the area they cover: the brightest in each
/// cell of a grid of about `n` cells, then the brightest of the rest.
fn spread(points: &[Point], n: usize) -> Vec<usize> {
    if points.len() <= n {
        return (0..points.len()).collect();
    }
    let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    for &(x, y) in points {
        (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
    }
    let side = (n as f64).sqrt().ceil();
    let cell = |&(x, y): &Point| {
        let cx = ((x - x0) / (x1 - x0).max(1e-9) * side).min(side - 1.0) as usize;
        let cy = ((y - y0) / (y1 - y0).max(1e-9) * side).min(side - 1.0) as usize;
        (cx, cy)
    };
    let mut taken = HashSet::new();
    let mut chosen: Vec<usize> = (0..points.len()).filter(|&i| taken.insert(cell(&points[i]))).take(n).collect();
    for i in 0..points.len() {
        if chosen.len() >= n {
            break;
        }
        if !chosen.contains(&i) {
            chosen.push(i);
        }
    }
    chosen
}

/// Triangles of each chosen star (`pick` indexes `points`) with two of its nearest chosen
/// neighbours; corners index `points`.
fn triangles(points: &[Point], pick: &[usize], neighbours: usize) -> Vec<Triangle> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for &i in pick {
        let p = points[i];
        let mut near: Vec<usize> = pick.iter().copied().filter(|&j| j != i).collect();
        near.sort_by(|&a, &b| distance(p, points[a]).total_cmp(&distance(p, points[b])));
        near.truncate(neighbours);
        for (k, &a) in near.iter().enumerate() {
            for &b in &near[k + 1..] {
                let mut key = [i, a, b];
                key.sort_unstable();
                if !seen.insert(key) {
                    continue;
                }
                // Each corner with the length of the side opposite it.
                let mut sides = [(distance(points[a], points[b]), i), (distance(points[b], p), a), (distance(p, points[a]), b)];
                sides.sort_by(|x, y| x.0.total_cmp(&y.0));
                let [(s0, c0), (s1, c1), (s2, c2)] = sides;
                // Tiny triangles have noisy shapes; near-equal sides make the corner order unreliable.
                if s0 < 10.0 || s1 / s0 < 1.02 || s2 / s1 < 1.02 {
                    continue;
                }
                out.push(Triangle { corners: [c0, c1, c2], shape: [s2 / s1, s1 / s0] });
            }
        }
    }
    out
}

/// Finds the nearest point within a distance, through a grid of cells that size.
struct Grid {
    cell: f64,
    cells: HashMap<(i64, i64), Vec<usize>>,
}

impl Grid {
    fn new(points: &[Point], cell: f64) -> Self {
        let mut cells: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
        for (i, &(x, y)) in points.iter().enumerate() {
            cells.entry(((x / cell).floor() as i64, (y / cell).floor() as i64)).or_default().push(i);
        }
        Self { cell, cells }
    }

    fn nearest(&self, points: &[Point], q: Point) -> Option<(usize, f64)> {
        let (cx, cy) = ((q.0 / self.cell).floor() as i64, (q.1 / self.cell).floor() as i64);
        let mut best: Option<(usize, f64)> = None;
        for dy in -1..=1 {
            for dx in -1..=1 {
                for &i in self.cells.get(&(cx + dx, cy + dy)).into_iter().flatten() {
                    let d = distance(points[i], q);
                    if d <= self.cell && best.is_none_or(|(_, bd)| d < bd) {
                        best = Some((i, d));
                    }
                }
            }
        }
        best
    }
}

/// Pairs each reference star with the nearest frame star within `tolerance` of where `t` puts it,
/// using each frame star once (for the closest pair).
fn pairs(reference: &[Point], frame: &[Point], grid: &Grid, t: &Homography) -> Vec<(usize, usize, f64)> {
    let mut found: Vec<(usize, usize, f64)> =
        reference.iter().enumerate().filter_map(|(i, &p)| grid.nearest(frame, t.apply(p)).map(|(j, d)| (i, j, d))).collect();
    found.sort_by(|a, b| a.2.total_cmp(&b.2));
    let mut used = HashSet::new();
    found.retain(|&(_, j, _)| used.insert(j));
    found
}

/// Finds the transform from `reference` to `frame` (both brightest first, in pixels of the same
/// image size).
pub fn align(reference: &[Star], frame: &[Star], p: &Params) -> Result<Alignment, String> {
    let rp: Vec<Point> = reference.iter().map(|s| (s.x, s.y)).collect();
    let fp: Vec<Point> = frame.iter().map(|s| (s.x, s.y)).collect();
    if rp.len() < p.min_matches || fp.len() < p.min_matches {
        return Err(format!("too few stars to match ({} and {})", rp.len(), fp.len()));
    }
    let grid = Grid::new(&fp, p.tolerance);
    let first = match_triangles(&rp, &fp, &grid, p.triangle_stars, p);
    if first.is_err() && p.retry_triangle_stars > p.triangle_stars && rp.len().max(fp.len()) > p.triangle_stars {
        return match_triangles(&rp, &fp, &grid, p.retry_triangle_stars, p);
    }
    first
}

/// [`align`] with triangles from `stars` stars of each frame.
fn match_triangles(rp: &[Point], fp: &[Point], grid: &Grid, stars: usize, p: &Params) -> Result<Alignment, String> {
    let rt = triangles(rp, &spread(rp, stars), p.neighbours);
    let ft = triangles(fp, &spread(fp, stars), p.neighbours);

    // Candidate triangle pairs, most alike first.
    let mut candidates: Vec<(f64, usize, usize)> = Vec::new();
    for (a, r) in rt.iter().enumerate() {
        for (b, f) in ft.iter().enumerate() {
            let d = (r.shape[0] - f.shape[0]).abs().max((r.shape[1] - f.shape[1]).abs());
            if d < p.shape_tolerance {
                candidates.push((d, a, b));
            }
        }
    }
    candidates.sort_by(|x, y| x.0.total_cmp(&y.0));

    // RANSAC: similarities from triangle pairs, scored by how many stars agree with them.
    let enough = rp.len().min(fp.len()) * 4 / 5;
    let mut guesses: Vec<(usize, Homography)> = Vec::new();
    for &(_, a, b) in candidates.iter().take(3000) {
        let from: Vec<Point> = rt[a].corners.iter().map(|&i| rp[i]).collect();
        let to: Vec<Point> = ft[b].corners.iter().map(|&i| fp[i]).collect();
        let Some(t) = fit_similarity(&from, &to) else { continue };
        let (scale, _) = t.scale_and_angle();
        if (scale - 1.0).abs() > p.max_scale_change || from.iter().zip(&to).any(|(&f, &q)| distance(t.apply(f), q) > p.tolerance) {
            continue;
        }
        let agree = rp.iter().filter(|&&q| grid.nearest(fp, t.apply(q)).is_some()).count();
        if agree >= p.min_matches.min(3) {
            guesses.push((agree, t));
        }
        if agree >= enough {
            break;
        }
    }
    // A similarity only fits part of a wide-angle frame, so the best few guesses are each refined
    // into a homography over all stars, and the one matching the most stars wins.
    guesses.sort_by(|x, y| y.0.cmp(&x.0));
    let mut best: Option<Alignment> = None;
    for (_, t) in guesses.iter().take(8) {
        if let Ok(a) = refine_with(rp, fp, grid, *t, p) {
            if best.as_ref().is_none_or(|b| (a.matches, -a.rms) > (b.matches, -b.rms)) {
                best = Some(a);
            }
        }
    }
    best.ok_or_else(|| "the stars did not match: no transform agrees with enough of them".into())
}

/// Improves a transform from `reference` to `frame` that is already roughly right (within the
/// tolerance for most stars): fits a homography to every matched star, matches again, and drops
/// the worst outliers.
pub fn refine(reference: &[Star], frame: &[Star], start: &Homography, p: &Params) -> Result<Alignment, String> {
    let rp: Vec<Point> = reference.iter().map(|s| (s.x, s.y)).collect();
    let fp: Vec<Point> = frame.iter().map(|s| (s.x, s.y)).collect();
    refine_with(&rp, &fp, &Grid::new(&fp, p.tolerance), *start, p)
}

fn refine_with(rp: &[Point], fp: &[Point], grid: &Grid, mut t: Homography, p: &Params) -> Result<Alignment, String> {
    let residual = |t: &Homography, m: &(usize, usize, f64)| distance(t.apply(rp[m.0]), fp[m.1]);
    let median = |d: &mut Vec<f64>| {
        d.sort_by(f64::total_cmp);
        d.get(d.len() / 2).copied()
    };
    for round in 0..6 {
        let matched = pairs(rp, fp, grid, &t);
        // Fit only the pairs the transform already fits well. The first round allows for a rough
        // guess (three times the median distance, at least `fit`). Later rounds keep to three
        // times the median distance of the pairs within `fit` (at least half a pixel): stars fit to
        // a tenth or two of a pixel, so points on the ground, which in neighbouring frames sit a
        // pixel or so from where the sky's motion puts them, drop out round by round.
        let limit = if round == 0 {
            median(&mut matched.iter().map(|m| m.2).collect()).map_or(p.fit, |m| (3.0 * m).max(p.fit))
        } else {
            median(&mut matched.iter().map(|m| m.2).filter(|&d| d <= p.fit).collect()).map_or(p.fit, |m| (3.0 * m).clamp(MIN_FIT, p.fit))
        };
        let good: Vec<&(usize, usize, f64)> = matched.iter().filter(|m| m.2 <= limit).collect();
        let from: Vec<Point> = good.iter().map(|m| rp[m.0]).collect();
        let to: Vec<Point> = good.iter().map(|m| fp[m.1]).collect();
        let fit = if from.len() >= 8 { fit_homography(&from, &to) } else { fit_similarity(&from, &to) };
        match fit {
            Some(f) => t = f,
            None => break,
        }
    }
    let fitting: Vec<f64> = pairs(rp, fp, grid, &t).iter().map(|m| residual(&t, m)).filter(|&d| d <= p.fit).collect();
    let needed = p.min_matches.max((p.min_match_fraction * rp.len().min(fp.len()) as f64).ceil() as usize);
    if fitting.len() < needed {
        return Err(format!("only {} stars matched (needs {needed})", fitting.len()));
    }
    let rms = (fitting.iter().map(|d| d * d).sum::<f64>() / fitting.len() as f64).sqrt();
    Ok(Alignment { transform: t, matches: fitting.len(), rms })
}

/// Lines up every frame of a sequence with `frames[reference]`. Each frame is first matched to its
/// neighbour nearer the reference, where the sky has barely moved, and the steps are chained into
/// a first guess that is then refined against the reference itself. Over a long sequence through a
/// wide-angle lens the sky's motion is far from a turn and a shift, so a direct match could fail.
/// A frame that cannot be matched (clouds, a bump) is skipped and the next one chains past it.
///
/// Points that stay put from the first frame to the last (lights and edges on the ground, hot
/// pixels) are left out first: between neighbouring frames the sky moves only a few pixels, so they
/// would otherwise pull the fit towards no motion at all.
pub fn align_sequence(frames: &[Vec<Star>], reference: usize, p: &Params) -> Vec<Result<Alignment, String>> {
    let n = frames.len();
    let mut out: Vec<Result<Alignment, String>> = (0..n).map(|_| Err("not aligned".to_string())).collect();
    if reference >= n {
        return out;
    }
    let moving = without_static(frames, reference, p);
    let frames = &moving;
    out[reference] = Ok(Alignment { transform: Homography::identity(), matches: frames[reference].len(), rms: 0.0 });
    for step in [1i64, -1] {
        let (mut last, mut to_last) = (reference, Homography::identity());
        let mut i = reference as i64 + step;
        while i >= 0 && (i as usize) < n {
            let f = i as usize;
            let guess = match align(&frames[last], &frames[f], p) {
                Ok(a) => Ok(a.transform.after(&to_last)),
                Err(_) => align(&frames[reference], &frames[f], p).map(|a| a.transform),
            };
            out[f] = guess.and_then(|g| refine(&frames[reference], &frames[f], &g, p));
            if let Ok(a) = &out[f] {
                (last, to_last) = (f, a.transform);
            }
            i += step;
        }
    }
    out
}

/// Moving stars that support the sky mask. Fit geometry with the bright
/// stars, then look for tracks among the faint detections as well. Some
/// frames have all their brightest stars in one part of the Milky Way.
#[cfg(feature = "raw")]
pub(crate) fn tracks(lists: &[&[Star]], transforms: &[Option<Homography>], fit: f64) -> Vec<Star> {
    let mid = lists.len() / 2;
    let reference = lists[mid];
    let mut support = vec![(0usize, 0usize, 0usize); reference.len()];
    let mut aligned = 0;
    for (&frame, transform) in lists.iter().zip(transforms) {
        let Some(t) = transform else { continue };
        aligned += 1;
        let points: Vec<_> = frame.iter().map(|s| (s.x, s.y)).collect();
        let grid = Grid::new(&points, fit);
        for (s, (hits, moving, still)) in reference.iter().zip(&mut support) {
            let at = (s.x, s.y);
            let projected = t.apply(at);
            if grid.nearest(&points, at).is_some_and(|(_, d)| d < 1.2) { *still += 1; }
            if let Some((j, d)) = grid.nearest(&points, projected) {
                *hits += 1;
                // Stationary lights and chance matches along textured edges
                // can fit a short track to within a couple of pixels.
                if d < 1.0 && distance(at, points[j]) > 1.5 && frame[j].peak > s.peak * 0.35 {
                    *moving += 1;
                }
            }
        }
    }
    reference.iter().zip(support).filter_map(|(&s, (hits, moving, still))| {
        let every = hits == aligned && (moving > 0 || still < aligned);
        let partial = hits >= 3.max(aligned.div_ceil(2)) && moving >= 2 && moving > still;
        (every || partial).then_some(s)
    }).collect()
}

/// The closest the refinement ever keeps to: centroids of faint stars wander by a few tenths.
const MIN_FIT: f64 = 0.5;

/// Within this many pixels, a point in the first, reference and last frames is the same point.
const STILL: f64 = 1.0;

/// The frames' stars without the points that sit still across the sequence: those at the same
/// place (within [`STILL`]) in the first, the reference and the last frame. If that leaves too few
/// stars (a short sequence, where nothing has moved yet), the frames are kept as they are.
pub fn without_static(frames: &[Vec<Star>], reference: usize, p: &Params) -> Vec<Vec<Star>> {
    let n = frames.len();
    if n < 3 || reference >= n {
        return frames.to_vec();
    }
    let points = |stars: &[Star]| stars.iter().map(|s| (s.x, s.y)).collect::<Vec<Point>>();
    let (first, last) = (points(&frames[0]), points(&frames[n - 1]));
    let (g_first, g_last) = (Grid::new(&first, STILL), Grid::new(&last, STILL));
    let still: Vec<Point> = points(&frames[reference]).into_iter().filter(|&q| g_first.nearest(&first, q).is_some() && g_last.nearest(&last, q).is_some()).collect();
    if still.is_empty() {
        return frames.to_vec();
    }
    let g_still = Grid::new(&still, STILL);
    let kept: Vec<Vec<Star>> = frames.iter().map(|f| f.iter().filter(|s| g_still.nearest(&still, (s.x, s.y)).is_none()).copied().collect()).collect();
    if kept[reference].len() < 2 * p.min_matches { frames.to_vec() } else { kept }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stars::tests::Rng;

    fn star(x: f64, y: f64, flux: f32) -> Star {
        Star { x, y, flux, peak: flux / 5.0, fwhm: 2.5, elongation: 1.1 }
    }

    fn brightest_first(mut stars: Vec<Star>) -> Vec<Star> {
        stars.sort_by(|a, b| b.flux.total_cmp(&a.flux));
        stars
    }

    /// A field of `n` stars on a 9504 x 6336 image.
    fn field(n: usize, rng: &mut Rng) -> Vec<Star> {
        brightest_first((0..n).map(|_| star(rng.next() * 9504.0, rng.next() * 6336.0, (1e3 * (1.0 + 50.0 * rng.next().powi(3))) as f32)).collect())
    }

    /// The same sky in a later frame: moved by `t`, with centroid noise, flux changes, some stars
    /// lost near the edges or in noise and some new ones.
    fn later(reference: &[Star], t: &Homography, rng: &mut Rng) -> Vec<Star> {
        let mut out: Vec<Star> = reference
            .iter()
            .filter_map(|s| {
                if rng.next() < 0.15 {
                    return None;
                }
                let (x, y) = t.apply((s.x, s.y));
                Some(star(x + 0.2 * rng.normal(), y + 0.2 * rng.normal(), s.flux * (0.8 + 0.4 * rng.next()) as f32))
            })
            .filter(|s| (0.0..9504.0).contains(&s.x) && (0.0..6336.0).contains(&s.y))
            .collect();
        for _ in 0..reference.len() / 7 {
            out.push(star(rng.next() * 9504.0, rng.next() * 6336.0, (1e3 * (1.0 + 10.0 * rng.next())) as f32));
        }
        brightest_first(out)
    }

    /// The sky turning by `degrees` about a point off the top of the frame (the celestial pole),
    /// seen with a little perspective.
    fn sky_turn(degrees: f64) -> Homography {
        let (px, py) = (3000.0, -9000.0);
        let turn = Homography::similarity(1.0, degrees.to_radians(), 0.0, 0.0);
        let to_pole = Homography::similarity(1.0, 0.0, -px, -py);
        let back = Homography::similarity(1.0, 0.0, px, py);
        let mut t = back.after(&turn.after(&to_pole));
        t.h[6] = 3e-8;
        t.h[7] = -2e-8;
        t
    }

    /// The sky turning by `degrees` about the celestial pole, seen through a 14 mm lens on a 61 MP
    /// full-frame sensor (3.76 micron pixels): K R K^-1, with the pole up and to the left, 45
    /// degrees from the middle of the view.
    fn wide_turn(degrees: f64) -> Homography {
        let f = 14.0 / 0.00376;
        let (cx, cy) = (4752.0, 3168.0);
        let (ax, ay, az) = (-0.35, -0.6, 0.72);
        let norm = (ax * ax + ay * ay + az * az as f64).sqrt();
        let (x, y, z) = (ax / norm, ay / norm, az / norm);
        let (s, c) = degrees.to_radians().sin_cos();
        let t = 1.0 - c;
        // Rodrigues' rotation about (x, y, z).
        let r = Homography {
            h: [
                t * x * x + c,
                t * x * y - s * z,
                t * x * z + s * y,
                t * x * y + s * z,
                t * y * y + c,
                t * y * z - s * x,
                t * x * z - s * y,
                t * y * z + s * x,
                t * z * z + c,
            ],
        };
        let k = Homography { h: [f, 0.0, cx, 0.0, f, cy, 0.0, 0.0, 1.0] };
        let k_inv = k.inverse().unwrap();
        k.after(&r.after(&k_inv))
    }

    #[test]
    fn a_wide_angle_sequence_lines_up() {
        let mut rng = Rng(21);
        let sky = field(400, &mut rng);
        let (n, mid) = (21, 10);
        // 20 s apart: the sky turns 15 degrees an hour.
        let truth: Vec<Homography> = (0..n).map(|i| wide_turn((i as f64 - mid as f64) * 20.0 / 240.0)).collect();
        let frames: Vec<Vec<Star>> = truth.iter().enumerate().map(|(i, t)| if i == mid { sky.clone() } else { later(&sky, t, &mut rng) }).collect();
        // A turn and shift is far off at the ends of the sequence...
        let ends = fit_similarity(&[(0.0, 0.0), (9503.0, 0.0), (0.0, 6335.0), (9503.0, 6335.0)], &[(0.0, 0.0), (9503.0, 0.0), (0.0, 6335.0), (9503.0, 6335.0)].map(|q| truth[0].apply(q))).unwrap();
        assert!(worst_error(&ends, &truth[0]) > 20.0, "the test sky moves too simply");
        // ...but the chained alignment follows it.
        for (i, (r, t)) in align_sequence(&frames, mid, &Params::default()).iter().zip(&truth).enumerate() {
            let a = r.as_ref().unwrap_or_else(|e| panic!("frame {i}: {e}"));
            let worst = worst_error(&a.transform, t);
            assert!(worst < 0.3, "frame {i}: off by up to {worst:.3} px");
        }
    }

    #[test]
    fn still_points_on_the_ground_are_left_out() {
        let mut rng = Rng(29);
        let sky = field(250, &mut rng);
        let (n, mid) = (9, 4);
        let truth: Vec<Homography> = (0..n).map(|i| wide_turn((i as f64 - mid as f64) * 0.05)).collect();
        // 80 bright, still points along the bottom: lights and rocks.
        let ground: Vec<Star> = (0..80).map(|i| star(100.0 + 117.0 * i as f64, 5600.0 + 300.0 * rng.next(), 3e4)).collect();
        let frames: Vec<Vec<Star>> = truth
            .iter()
            .map(|t| {
                let mut f = later(&sky, t, &mut rng);
                f.extend(ground.iter().map(|g| star(g.x + 0.05 * rng.normal(), g.y + 0.05 * rng.normal(), g.flux)));
                brightest_first(f)
            })
            .collect();
        let kept = without_static(&frames, mid, &Params::default());
        let on_ground = |s: &Star| ground.iter().any(|g| (g.x - s.x).abs() < 1.0 && (g.y - s.y).abs() < 1.0);
        assert!(kept.iter().all(|f| !f.iter().any(on_ground)), "a ground point was kept");
        for (i, (r, t)) in align_sequence(&frames, mid, &Params::default()).iter().zip(&truth).enumerate() {
            let a = r.as_ref().unwrap_or_else(|e| panic!("frame {i}: {e}"));
            let truth_from_mid = t.after(&truth[mid].inverse().unwrap());
            let worst = worst_error(&a.transform, &truth_from_mid);
            assert!(worst < 0.3, "frame {i}: off by up to {worst:.3} px");
        }
    }

    #[test]
    fn a_lost_frame_is_skipped() {
        let mut rng = Rng(23);
        let sky = field(300, &mut rng);
        let truth: Vec<Homography> = (0..7).map(|i| wide_turn((i as f64 - 3.0) * 0.1)).collect();
        let mut frames: Vec<Vec<Star>> = truth.iter().map(|t| later(&sky, t, &mut rng)).collect();
        frames[5] = field(4, &mut rng); // clouds
        let result = align_sequence(&frames, 3, &Params::default());
        assert!(result[5].is_err());
        for i in [0, 1, 2, 3, 4, 6] {
            let a = result[i].as_ref().unwrap_or_else(|e| panic!("frame {i}: {e}"));
            assert!(worst_error(&a.transform, &truth[i].after(&truth[3].inverse().unwrap())) < 0.3, "frame {i}");
        }
    }

    /// After a gap, a frame may have to be matched straight to one the sky has turned degrees
    /// from (here 5 and 7 degrees through a 14 mm lens: the corners move 370 to 1340 px). It should
    /// be lined up, or refused, but never matched wrongly.
    #[test]
    fn a_big_jump_is_matched_or_refused_never_wrong() {
        for (degrees, at_least) in [(5.0, 20), (7.0, 18)] {
            let truth = wide_turn(degrees);
            let mut right = 0;
            for seed in 31..51 {
                let mut rng = Rng(seed);
                let sky = field(500, &mut rng);
                let frame = later(&sky, &truth, &mut rng);
                if let Ok(a) = align(&sky, &frame, &Params::default()) {
                    let worst = worst_error(&a.transform, &truth);
                    assert!(worst < 0.5, "{degrees} degrees, seed {seed}: {} matches, off by up to {worst:.1} px", a.matches);
                    right += 1;
                }
            }
            assert!(right >= at_least, "{degrees} degrees: only {right} of 20 lined up");
        }
    }

    fn worst_error(found: &Homography, truth: &Homography) -> f64 {
        let mut worst = 0f64;
        for i in 0..=8 {
            for j in 0..=6 {
                let p = (i as f64 * 1188.0, j as f64 * 1056.0);
                worst = worst.max(distance(found.apply(p), truth.apply(p)));
            }
        }
        worst
    }

    #[test]
    fn finds_the_turn_of_the_sky() {
        let mut rng = Rng(3);
        let reference = field(300, &mut rng);
        let truth = sky_turn(1.5);
        let frame = later(&reference, &truth, &mut rng);
        let a = align(&reference, &frame, &Params::default()).unwrap();
        assert!(a.matches >= 200, "{} matches", a.matches);
        assert!(a.rms < 0.4, "rms {}", a.rms);
        let worst = worst_error(&a.transform, &truth);
        assert!(worst < 0.3, "transform off by up to {worst:.3} px");
    }

    #[test]
    fn lights_on_the_ground_do_not_pull_the_fit() {
        let mut rng = Rng(5);
        let mut reference = field(200, &mut rng);
        let truth = sky_turn(-0.8);
        let mut frame = later(&reference, &truth, &mut rng);
        // Bright lights along the bottom stay where they are.
        for i in 0..40 {
            let light = star(200.0 + 230.0 * i as f64, 5800.0 + 150.0 * (i % 3) as f64, 2e5);
            reference.push(light);
            frame.push(light);
        }
        let (reference, frame) = (brightest_first(reference), brightest_first(frame));
        let a = align(&reference, &frame, &Params::default()).unwrap();
        assert!(worst_error(&a.transform, &truth) < 0.3);
    }

    #[test]
    fn the_same_frame_gives_the_identity() {
        let mut rng = Rng(9);
        let reference = field(150, &mut rng);
        let a = align(&reference, &reference, &Params::default()).unwrap();
        assert_eq!(a.matches, 150);
        assert!(worst_error(&a.transform, &Homography::identity()) < 1e-6);
    }

    #[test]
    fn unrelated_skies_do_not_match() {
        let mut rng = Rng(13);
        let (a, b) = (field(150, &mut rng), field(150, &mut rng));
        assert!(align(&a, &b, &Params::default()).is_err());
        assert!(align(&a[..5], &a[..5], &Params::default()).is_err());
    }
}
