//! Lining up handheld photos on what they show, and telling when that cannot be done.
//!
//! [`Guide::new`] makes a small copy of a photo with the brightness and contrast around each point
//! evened out, so that photos of very different exposures look alike. [`Reference::line_up`] follows
//! corners, spread over the picture, from the reference to another photo and back, and fits the
//! perspective transform most of them agree with. Then it compares the two pictures place by place and
//! gives a [`Verdict`]: the photos fit, they fit in part (moving water, near branches that shifted
//! against the background), or they do not belong together and must not be stacked.
//!
//! The limits were set with brackets of real handheld photos up to 6.6 stops apart, photos of the same
//! place from a few steps away, and simulated movement: see `docs/20261225-stacking-research.md`.

use rayon::prelude::*;

use crate::geometry::{Homography, Point, fit_homography};
use crate::image::{Plane, Rgb};

/// The longest side of the small copy the photos are lined up on.
const WORK_SIDE: usize = 2400;
/// Corners are looked for in this many cells along the long and the short side, this many in each.
const CELLS: (usize, usize) = (16, 12);
const PER_CELL: usize = 4;
/// Corners are followed in a window of 21 x 21 pixels, on up to 5 sizes of the picture.
const HALF_WINDOW: usize = 10;
const LEVELS: usize = 5;
/// A corner followed to the other photo and back must return to within this many pixels.
const RETURN: f32 = 0.5;
/// A corner agrees with a transform when it lands within this many pixels.
const AGREE: f64 = 1.5;
/// A corner this near to where it was has not moved.
const STILL: f64 = 0.15;
/// Photos that move less than this, in their own pixels, are used as they are.
const UNMOVED: f64 = 0.3;
/// A photo with fewer corners than this shows too little to line others up on.
const ENOUGH: usize = 50;
/// Two places are alike when their correlation (-1 to 1) is above this.
const ALIKE: f32 = 0.5;

/// Whether a photo can be stacked with the reference.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// The photo fits the reference nearly everywhere.
    Good,
    /// It fits in places; the rest moved, or stands nearer. [`Match::map`] says where.
    Partly,
    /// The two are too far apart, or do not show the same thing. The transform means nothing.
    No,
}

/// What [`Match::map`] says about a place.
pub const UNKNOWN: u8 = 0;
pub const SAME: u8 = 1;
pub const DIFFERENT: u8 = 2;

/// How a photo fits the reference.
#[derive(Clone, Debug)]
pub struct Match {
    pub verdict: Verdict,
    /// Where a point of the reference is in the photo, in pixels of the full-size pictures.
    pub transform: Homography,
    /// The camera stood still, whatever moved in front of it: use the photo as it is. The transform then
    /// changes nothing.
    pub still: bool,
    /// The share of corners that agree with the transform, of those both photos show well.
    pub agree: f32,
    /// The share of the picture that looks the same once lined up, of what can be judged.
    pub alike: f32,
    /// The reference in small, place by place: [`SAME`], [`DIFFERENT`], or [`UNKNOWN`] where one of
    /// the photos is black, blown out, plain, or does not reach.
    pub map: Plane<u8>,
}

impl Match {
    /// The furthest any corner of the picture moves, in pixels.
    pub fn movement(&self, width: usize, height: usize) -> f64 {
        movement(&self.transform, width, height)
    }
}

fn movement(t: &Homography, width: usize, height: usize) -> f64 {
    let (w, h) = (width as f64, height as f64);
    [(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)].iter().map(|&p| distance(t.apply(p), p)).fold(0.0, f64::max)
}

/// A photo made ready for lining up.
pub struct Guide {
    pub(crate) width: usize,
    pub(crate) height: usize,
    /// Full-size pixels per pixel of `levels[0]`.
    factor: usize,
    /// The brightness (0 to 255, in steps of 1/256) it is all made from.
    grey: Plane<u16>,
    /// The evened-out picture, each level half the size of the one before.
    levels: Vec<Plane<f32>>,
    /// Where `levels[0]` is neither black nor blown out.
    usable: Plane<bool>,
    /// A smoother evened-out picture at half the size of `levels[0]`, to compare places with: noise
    /// must not make the same place look different.
    soft: Plane<f32>,
}

impl Guide {
    pub fn new(photo: &Rgb<u8>) -> Guide {
        let grey = small_grey(photo, Guide::factor(photo.width, photo.height));
        let grey = Plane { width: grey.width, height: grey.height, data: grey.data.par_iter().map(|&v| (v * 256.0).round() as u16).collect() };
        Guide::from_grey(photo.width, photo.height, grey)
    }

    fn factor(width: usize, height: usize) -> usize {
        width.max(height).div_ceil(WORK_SIDE).max(1)
    }

    /// The size of [`Guide::grey`] for photos of `width` x `height`.
    pub(crate) fn grey_size(width: usize, height: usize) -> (usize, usize) {
        let factor = Guide::factor(width, height);
        ((width / factor).max(1), (height / factor).max(1))
    }

    /// What [`Guide::from_grey`] makes the same guide from again.
    pub(crate) fn grey(&self) -> &Plane<u16> {
        &self.grey
    }

    pub(crate) fn from_grey(width: usize, height: usize, whole: Plane<u16>) -> Guide {
        let factor = Guide::factor(width, height);
        let grey = Plane { width: whole.width, height: whole.height, data: whole.data.par_iter().map(|&v| v as f32 / 256.0).collect() };
        let visible = map(&grey, |v| if v > 3.0 && v < 250.0 { 1.0 } else { 0.0 });
        let usable = blur(&visible, 4.0);
        let usable = Plane { width: usable.width, height: usable.height, data: usable.data.iter().map(|&v| v > 0.6).collect() };
        let light = map(&grey, |v| (v / 255.0).powf(2.2));
        let crisp = even_out(&map(&light, |v| (v + 1.0 / 1024.0).log2()), 16.0, 0.15);
        let mut levels = vec![map(&blur(&crisp, 0.7), |v| v.clamp(-2.56, 2.54) * 50.0)];
        while levels.len() < LEVELS && levels[levels.len() - 1].width.min(levels[levels.len() - 1].height) >= 80 {
            levels.push(half_size(&levels[levels.len() - 1]));
        }
        let soft = even_out(&map(&halve(&blur(&light, 2.0)), |v| (v + 1.0 / 256.0).log2()), 8.0, 0.3);
        let soft = blur(&map(&soft, |v| v.clamp(-2.56, 2.54) * 50.0), 1.0);
        Guide { width, height, factor, grey: whole, levels, usable, soft }
    }

    /// From pixels of the small copy to pixels of the photo (pixel centres are whole numbers).
    fn to_full(&self) -> Homography {
        let f = self.factor as f64;
        Homography::similarity(f, 0.0, (f - 1.0) / 2.0, (f - 1.0) / 2.0)
    }

    fn usable_at(&self, (x, y): Point) -> bool {
        let (x, y) = (x.round(), y.round());
        x >= 0.0 && y >= 0.0 && x < self.usable.width as f64 && y < self.usable.height as f64 && self.usable.at(x as usize, y as usize)
    }
}

/// The photo the others are lined up on.
pub struct Reference {
    guide: Guide,
    corners: Vec<Point>,
}

/// A transform, in pixels of the small copies, and which corners agree with it.
struct Fit {
    transform: Homography,
    agree: Vec<bool>,
    /// The corners did not move, so the camera did not.
    still: bool,
}

impl Fit {
    fn count(&self) -> usize {
        self.agree.iter().filter(|&&a| a).count()
    }
}

impl Reference {
    pub fn new(guide: Guide) -> Reference {
        let corners = corners(&guide.levels[0]);
        Reference { guide, corners }
    }

    pub(crate) fn guide(&self) -> &Guide {
        &self.guide
    }

    /// Whether the photo shows enough to line others up on it. A plain or black one does not.
    pub fn sees_enough(&self) -> bool {
        self.corners.len() >= ENOUGH
    }

    /// Finds how `photo` moved against the reference. `near` is a good first guess if there is one: the
    /// transform of the photo before.
    pub fn line_up(&self, photo: &Guide, near: Option<&Homography>) -> Match {
        let none = |agree, alike, map| Match { verdict: Verdict::No, transform: Homography::identity(), still: false, agree, alike, map };
        let empty = || Plane::new(self.guide.soft.width, self.guide.soft.height);
        if (photo.width, photo.height) != (self.guide.width, self.guide.height) {
            return none(0.0, 0.0, empty());
        }
        let full = self.guide.to_full();
        let small = full.inverse().expect("a scale");
        let n = self.corners.len();
        let mut best: Option<Fit> = None;
        for guess in 0..3 {
            let guess = match guess {
                0 => Some(Homography::identity()),
                1 => near.map(|t| small.after(&t.after(&full))),
                _ => Some(self.shift(photo)),
            };
            if let Some(fit) = guess.and_then(|g| self.follow(photo, &g))
                && best.as_ref().is_none_or(|b| fit.still || fit.count() > b.count())
            {
                best = Some(fit);
            }
            if best.as_ref().is_some_and(|b| b.still || b.count() * 2 > n) {
                break;
            }
        }
        let Some(mut best) = best else { return none(0.0, 0.0, empty()) };
        let moves = |t: &Homography| movement(&full.after(&t.after(&small)), photo.width, photo.height);
        if best.still || moves(&best.transform) < UNMOVED {
            let (map, alike, _) = self.compare(photo, &Homography::identity());
            let agree = best.count() as f32 / n as f32;
            return Match { verdict: if alike >= 0.85 { Verdict::Good } else { Verdict::Partly }, transform: Homography::identity(), still: true, agree, alike, map };
        }
        // The answer is a better first guess than any of those: more corners may be found from it.
        for _ in 0..4 {
            match self.follow(photo, &best.transform) {
                Some(fit) if fit.count() * 20 > best.count() * 21 => best = fit,
                _ => break,
            }
        }
        let t = &best.transform;
        // Corners in a part that is black or blown out in one of the photos say nothing.
        let (mut seen, mut agree) = (0, 0);
        for (&p, &a) in self.corners.iter().zip(&best.agree) {
            if self.guide.usable_at(p) && photo.usable_at(t.apply(p)) {
                seen += 1;
                agree += a as usize;
            }
        }
        let agree = if seen == 0 { 0.0 } else { agree as f32 / seen as f32 };
        if best.count() < 30 || !possible(t, self.guide.levels[0].width, self.guide.levels[0].height) {
            return none(agree, 0.0, empty());
        }
        let (map, alike, judged) = self.compare(photo, t);
        if agree < 0.10 || alike < 0.6 || judged < 0.1 {
            return none(agree, alike, map);
        }
        let verdict = if alike >= 0.85 && agree >= 0.3 { Verdict::Good } else { Verdict::Partly };
        Match { verdict, transform: full.after(&t.after(&small)), still: false, agree, alike, map }
    }

    /// The shift that makes the smallest copies look most alike.
    fn shift(&self, photo: &Guide) -> Homography {
        let level = self.guide.levels.len() - 1;
        let (a, b) = (&self.guide.levels[level], &photo.levels[level]);
        let (w, h) = (a.width as i32, a.height as i32);
        let (rx, ry) = (w * 3 / 10, h * 3 / 10);
        let best = (-ry..=ry)
            .into_par_iter()
            .flat_map_iter(|dy| (-rx..=rx).map(move |dx| (dx, dy)))
            .map(|(dx, dy)| {
                let (mut ab, mut aa, mut bb) = (0.0f32, 1.0f32, 1.0f32);
                let (x0, x1) = (0.max(-dx) as usize, w.min(w - dx) as usize);
                for y in 0.max(-dy)..h.min(h - dy) {
                    let ra = &a.data[y as usize * a.width..][x0..x1];
                    let rb = &b.data[(y + dy) as usize * b.width..][(x0 as i32 + dx) as usize..(x1 as i32 + dx) as usize];
                    for (&u, &v) in ra.iter().zip(rb) {
                        ab += u * v;
                        aa += u * u;
                        bb += v * v;
                    }
                }
                (ab / (aa * bb).sqrt(), dx, dy)
            })
            .reduce(|| (f32::MIN, 0, 0), |p, q| if (q.0, -q.1.abs(), -q.2.abs(), q.1, q.2) > (p.0, -p.1.abs(), -p.2.abs(), p.1, p.2) { q } else { p });
        let s = (1 << level) as f64;
        Homography::similarity(1.0, 0.0, best.1 as f64 * s, best.2 as f64 * s)
    }

    /// Follows every corner to `photo`, starting where `guess` puts it, and fits a transform.
    fn follow(&self, photo: &Guide, guess: &Homography) -> Option<Fit> {
        let (a, b) = (&self.guide.levels, &photo.levels);
        let found: Vec<Option<Point>> = self
            .corners
            .par_iter()
            .map(|&p| {
                let start = guess.apply(p);
                let p = (p.0 as f32, p.1 as f32);
                let q = follow_point(a, b, p, (start.0 as f32, start.1 as f32))?;
                let back = follow_point(b, a, q, p)?;
                ((back.0 - p.0).hypot(back.1 - p.1) < RETURN).then_some((q.0 as f64, q.1 as f64))
            })
            .collect();
        let (from, to): (Vec<Point>, Vec<Point>) = self.corners.iter().zip(&found).filter_map(|(&p, q)| q.map(|q| (p, q))).unzip();
        let transform = agreed(&from, &to)?;
        let agree = self.corners.iter().zip(&found).map(|(&p, q)| q.is_some_and(|q| distance(transform.apply(p), q) < AGREE)).collect();
        // On a tripod some corners stay exactly where they were, even if more of them are stars or
        // clouds that all move together. After a small movement of the camera only a few do, by chance.
        let unmoved = from.iter().zip(&to).filter(|&(&p, &q)| distance(p, q) < STILL).count();
        let follows = from.iter().zip(&to).filter(|&(&p, &q)| distance(transform.apply(p), q) < STILL).count();
        let still = unmoved >= (from.len() / 10).max(30) && follows < 3 * unmoved;
        Some(Fit { transform, agree, still })
    }

    /// Compares the lined-up pictures in windows about 30 pixels of `levels[0]` wide. Returns the map, the
    /// share that is alike of what could be judged, and the share that could be judged.
    fn compare(&self, photo: &Guide, transform: &Homography) -> (Plane<u8>, f32, f32) {
        let (a, b) = (&self.guide.soft, &photo.soft);
        let (w, h) = (a.width, a.height);
        // `soft` is `levels[0]` at half the size.
        let double = Homography::similarity(2.0, 0.0, 0.5, 0.5);
        let t = double.inverse().expect("a scale").after(&transform.after(&double));
        // Sums over the places both photos show: how many, a, b, a a, b b, a b.
        let mut sums: [Plane<f32>; 6] = std::array::from_fn(|_| Plane::new(w, h));
        {
            let [s0, s1, s2, s3, s4, s5] = &mut sums;
            let rows = s0.data.par_chunks_mut(w).zip(s1.data.par_chunks_mut(w)).zip(s2.data.par_chunks_mut(w));
            let rows = rows.zip(s3.data.par_chunks_mut(w)).zip(s4.data.par_chunks_mut(w)).zip(s5.data.par_chunks_mut(w));
            rows.enumerate().for_each(|(y, (((((n, sa), sb), aa), bb), ab))| {
                for x in 0..w {
                    let p = (x as f64, y as f64);
                    let q = t.apply(p);
                    if !(q.0 >= 0.0 && q.1 >= 0.0 && q.0 <= (b.width - 1) as f64 && q.1 <= (b.height - 1) as f64) {
                        continue;
                    }
                    if !self.guide.usable_at(double.apply(p)) || !photo.usable_at(double.apply(q)) {
                        continue;
                    }
                    let (u, v) = (a.at(x, y), bilinear(b, q.0 as f32, q.1 as f32));
                    (n[x], sa[x], sb[x], aa[x], bb[x], ab[x]) = (1.0, u, v, u * u, v * v, u * v);
                }
            });
        }
        let shown: Vec<bool> = sums[0].data.iter().map(|&n| n > 0.0).collect();
        let [n, sa, sb, aa, bb, ab] = sums.map(|s| blur(&s, 4.0));
        let mut map = Plane::new(w, h);
        map.data.par_iter_mut().enumerate().for_each(|(i, m)| {
            let k = n.data[i];
            if !shown[i] || k < 0.5 {
                return;
            }
            let (ma, mb) = (sa.data[i] / k, sb.data[i] / k);
            let (va, vb) = (aa.data[i] / k - ma * ma, bb.data[i] / k - mb * mb);
            if va > 60.0 && vb > 60.0 {
                let c = (ab.data[i] / k - ma * mb) / (va * vb).sqrt();
                *m = if c > ALIKE { SAME } else { DIFFERENT };
            }
        });
        let judged = map.data.iter().filter(|&&m| m != UNKNOWN).count();
        let same = map.data.iter().filter(|&&m| m == SAME).count();
        (map, same as f32 / judged.max(1) as f32, judged as f32 / (w * h) as f32)
    }
}

/// Places of the reference to compare fine detail at, to find photos blurred by camera shake.
pub struct Detail {
    places: Vec<(usize, usize, [f32; DIRECTIONS])>,
}

/// A photo with less than this much of the fine detail of the sharpest one is blurred. In the brackets
/// this was tried on, the photos that looked shaken had 63 to 69 %, the others 79 % or more.
pub const BLURRED: f32 = 0.72;

const DIRECTIONS: usize = 8;
/// Detail is compared at up to this many places of 96 x 96 pixels of the full-size photos.
const PLACES: usize = 60;
const PLACE: usize = 96;

impl Detail {
    /// `photo` is the reference itself, full size.
    pub fn new(reference: &Reference, photo: &Rgb<u8>) -> Detail {
        let full = reference.guide.to_full();
        let all = &reference.corners;
        let chosen: Vec<Point> = (0..PLACES.min(all.len())).map(|i| full.apply(all[i * all.len() / PLACES.min(all.len())])).collect();
        let places = chosen.into_par_iter().filter_map(|(x, y)| {
            let (x, y) = ((x as usize).checked_sub(PLACE / 2)?, (y as usize).checked_sub(PLACE / 2)?);
            Some((x, y, detail(photo, x, y)?))
        });
        Detail { places: places.collect() }
    }

    /// The places as numbers, each its x, y and detail along every direction; and back.
    pub(crate) fn values(&self) -> Vec<[f32; DIRECTIONS + 2]> {
        let all = |(x, y, d): &(usize, usize, [f32; DIRECTIONS])| std::array::from_fn(|i| [*x as f32, *y as f32].get(i).copied().unwrap_or_else(|| d[i - 2]));
        self.places.iter().map(all).collect()
    }

    pub(crate) fn from_values(values: &[f32]) -> Detail {
        let places = values.as_chunks::<{ DIRECTIONS + 2 }>().0;
        Detail { places: places.iter().map(|v| (v[0] as usize, v[1] as usize, std::array::from_fn(|i| v[i + 2]))).collect() }
    }

    /// How much fine detail `photo`, lined up on the reference, has compared with it: 1 for as much, less
    /// if it is blurred. Shake blurs along one direction, so the worst of several directions counts. `None`
    /// if too few places can be compared.
    pub fn compare(&self, photo: &Rgb<u8>, fit: &Match) -> Option<f32> {
        let (sx, sy) = (fit.map.width as f32 / photo.width as f32, fit.map.height as f32 / photo.height as f32);
        let pairs: Vec<([f32; DIRECTIONS], [f32; DIRECTIONS])> = self
            .places
            .par_iter()
            .filter_map(|&(x, y, there)| {
                let (mx, my) = (((x + PLACE / 2) as f32 * sx) as usize, ((y + PLACE / 2) as f32 * sy) as usize);
                let same = mx < fit.map.width && my < fit.map.height && fit.map.at(mx, my) == SAME;
                Some((there, same.then(|| detail(photo, x, y))??))
            })
            .collect();
        if pairs.len() < 10 {
            return None;
        }
        let middle = |mut v: Vec<f32>| {
            v.sort_unstable_by(f32::total_cmp);
            v[v.len() / 2]
        };
        let shares = (0..DIRECTIONS).map(|d| middle(pairs.iter().map(|p| p.1[d]).collect()) / middle(pairs.iter().map(|p| p.0[d]).collect()).max(1e-6));
        Some(shares.fold(f32::MAX, f32::min))
    }
}

/// The fine detail in the place at (x, y), along each direction, compared with the coarse contrast there, so
/// that exposures can be compared. `None` where there is little to see, or part is blown out or too dark
/// (there, noise and JPEG compression pass for detail).
fn detail(photo: &Rgb<u8>, x: usize, y: usize) -> Option<[f32; DIRECTIONS]> {
    if x + PLACE > photo.width || y + PLACE > photo.height {
        return None;
    }
    let mut light = Plane::new(PLACE, PLACE);
    let mut lost = 0;
    for (row, line) in light.data.chunks_exact_mut(PLACE).enumerate() {
        for (v, p) in line.iter_mut().zip(photo.row(y + row)[x * 3..].chunks_exact(3)) {
            let grey = 0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32;
            lost += !(16.0..248.0).contains(&grey) as usize;
            *v = 2.2 * grey.max(1.0).log2();
        }
    }
    if lost > PLACE * PLACE / 5 {
        return None;
    }
    let coarse = blur(&light, 6.0);
    let mean = coarse.data.iter().sum::<f32>() / coarse.data.len() as f32;
    let contrast = (coarse.data.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / coarse.data.len() as f32).sqrt();
    if contrast < 0.1 {
        return None;
    }
    let fine = blur(&light, 1.2);
    Some(std::array::from_fn(|d| {
        let (s, c) = (d as f32 * std::f32::consts::PI / DIRECTIONS as f32).sin_cos();
        let (dx, dy) = (2.0 * c, 2.0 * s);
        let edge = 6;
        let mut steps: Vec<f32> = (edge..PLACE - edge)
            .flat_map(|y| (edge..PLACE - edge).map(move |x| (x as f32, y as f32)))
            .map(|(x, y)| (bilinear(&fine, x + dx, y + dy) - bilinear(&fine, x - dx, y - dy)).abs())
            .collect();
        // The steepest twentieth: how sharp the edges are, however few there are.
        let steep = steps.len() * 19 / 20;
        *steps.select_nth_unstable_by(steep, f32::total_cmp).1 / contrast
    }))
}

fn distance(a: Point, b: Point) -> f64 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

/// Whether a hand can move a camera like this: the picture is not folded or mirrored, nor much bigger
/// or smaller.
fn possible(t: &Homography, width: usize, height: usize) -> bool {
    let (w, h) = (width as f64, height as f64);
    let c = [(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)];
    if c.iter().any(|&(x, y)| t.h[6] * x + t.h[7] * y + t.h[8] <= 0.0) {
        return false;
    }
    let c = c.map(|p| t.apply(p));
    let mut area = 0.0;
    for i in 0..4 {
        let (p, q, r) = (c[i], c[(i + 1) % 4], c[(i + 2) % 4]);
        if (q.0 - p.0) * (r.1 - q.1) - (q.1 - p.1) * (r.0 - q.0) <= 0.0 {
            return false;
        }
        area += (p.0 * q.1 - q.0 * p.1) / 2.0;
    }
    (0.4..2.5).contains(&(area / (w * h)))
}

/// The transform most pairs of points agree with (RANSAC), then refined with all that do.
fn agreed(from: &[Point], to: &[Point]) -> Option<Homography> {
    let n = from.len();
    if n < 12 {
        return None;
    }
    // Pairs further off than the limit all count the same, nearer ones by their distance.
    let cost = |t: &Homography| -> f64 { from.iter().zip(to).map(|(&p, &q)| distance(t.apply(p), q).min(AGREE).powi(2)).sum() };
    // The same numbers every time, so the same photos always give the same picture.
    let mut state = 0x9E37_79B9_7F4A_7C15u64;
    let mut random = |n: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 33) as usize % n
    };
    let mut best: Option<(f64, Homography)> = None;
    let (mut tried, mut needed) = (0, 2000);
    while tried < needed {
        tried += 1;
        let mut pick = [0; 4];
        for i in 0..4 {
            pick[i] = random(n);
            while pick[..i].contains(&pick[i]) {
                pick[i] = random(n);
            }
        }
        let Some(t) = fit_homography(&pick.map(|i| from[i]), &pick.map(|i| to[i])) else { continue };
        let c = cost(&t);
        // Not a number: the four points were nearly on a line.
        if c.is_finite() && best.as_ref().is_none_or(|b| c < b.0) {
            best = Some((c, t));
            let share = from.iter().zip(to).filter(|&(&p, &q)| distance(t.apply(p), q) < AGREE).count() as f64 / n as f64;
            // Enough tries that four agreeing points were picked at least once, 999 times in 1000.
            let miss = (1.0 - share.powi(4)).clamp(1e-9, 1.0 - 1e-9);
            needed = needed.min(((0.001f64).ln() / miss.ln()).ceil() as usize).max(50);
        }
    }
    let (mut lowest, mut t) = best?;
    for limit in [2.0 * AGREE, 1.5 * AGREE, AGREE, AGREE, AGREE] {
        let (f, g): (Vec<Point>, Vec<Point>) = from.iter().zip(to).filter(|&(&p, &q)| distance(t.apply(p), q) < limit).map(|(&p, &q)| (p, q)).unzip();
        let Some(refined) = fit_homography(&f, &g) else { break };
        let c = cost(&refined);
        if c < lowest {
            (lowest, t) = (c, refined);
        }
    }
    Some(t)
}

/// The strongest corners of each cell of a grid over the picture (Shi and Tomasi's measure).
fn corners(p: &Plane<f32>) -> Vec<Point> {
    let (nx, ny) = if p.width >= p.height { CELLS } else { (CELLS.1, CELLS.0) };
    let (cw, ch) = (p.width / nx, p.height / ny);
    if cw < 8 || ch < 8 {
        return Vec::new();
    }
    let apart = (cw.min(ch) / 5).max(2) as f64;
    (0..nx * ny)
        .into_par_iter()
        .flat_map_iter(|cell| {
            let (x0, y0) = ((cell % nx) * cw, (cell / nx) * ch);
            // Products of the slopes, summed over 5 x 5 pixels.
            let (gw, gh) = (cw + 4, ch + 4);
            let mut slopes = vec![[0.0f32; 3]; gw * gh];
            let at = |x: isize, y: isize| p.at(x.clamp(0, p.width as isize - 1) as usize, y.clamp(0, p.height as isize - 1) as usize);
            for (i, s) in slopes.iter_mut().enumerate() {
                let (x, y) = ((x0 + i % gw) as isize - 2, (y0 + i / gw) as isize - 2);
                let row = |dy: isize| at(x + 1, y + dy) - at(x - 1, y + dy);
                let col = |dx: isize| at(x + dx, y + 1) - at(x + dx, y - 1);
                let (gx, gy) = ((row(-1) + 2.0 * row(0) + row(1)) / 8.0, (col(-1) + 2.0 * col(0) + col(1)) / 8.0);
                *s = [gx * gx, gy * gy, gx * gy];
            }
            let mut strength: Vec<(f32, usize)> = (0..cw * ch)
                .map(|i| {
                    let (x, y) = (i % cw, i / cw);
                    let mut s = [0.0f32; 3];
                    for row in slopes.chunks_exact(gw).skip(y).take(5) {
                        for g in &row[x..x + 5] {
                            s = [s[0] + g[0], s[1] + g[1], s[2] + g[2]];
                        }
                    }
                    ((s[0] + s[1] - ((s[0] - s[1]).powi(2) + 4.0 * s[2] * s[2]).sqrt()) / 50.0, i)
                })
                .collect();
            strength.sort_unstable_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
            let least = (strength[0].0 * 0.05).max(1.0);
            let mut found: Vec<Point> = Vec::with_capacity(PER_CELL);
            for &(s, i) in &strength {
                if s < least || found.len() == PER_CELL {
                    break;
                }
                let q = ((x0 + i % cw) as f64, (y0 + i / cw) as f64);
                if found.iter().all(|&f| distance(f, q) >= apart) {
                    found.push(q);
                }
            }
            found
        })
        .collect()
}

const WINDOW: usize = 2 * HALF_WINDOW + 1;
const WIDER: usize = WINDOW + 2;

/// A square of `N` x `N` values around (cx, cy), between the pixels. Past the edge, the edge's.
fn window<const N: usize>(p: &Plane<f32>, cx: f32, cy: f32, out: &mut [[f32; N]; N]) {
    let half = (N / 2) as f32;
    let (x, y) = (cx - half, cy - half);
    let (x0, y0) = (x.floor(), y.floor());
    let (fx, fy) = (x - x0, y - y0);
    let (x0, y0) = (x0 as isize, y0 as isize);
    let inside = x0 >= 0 && y0 >= 0 && x0 as usize + N < p.width && y0 as usize + N < p.height;
    let (w00, w01, w10, w11) = ((1.0 - fx) * (1.0 - fy), fx * (1.0 - fy), (1.0 - fx) * fy, fx * fy);
    for (j, line) in out.iter_mut().enumerate() {
        if inside {
            let top = &p.data[(y0 as usize + j) * p.width + x0 as usize..][..N + 1];
            let bottom = &p.data[(y0 as usize + j + 1) * p.width + x0 as usize..][..N + 1];
            for (i, v) in line.iter_mut().enumerate() {
                *v = top[i] * w00 + top[i + 1] * w01 + bottom[i] * w10 + bottom[i + 1] * w11;
            }
        } else {
            let at = |x: isize, y: isize| p.at(x.clamp(0, p.width as isize - 1) as usize, y.clamp(0, p.height as isize - 1) as usize);
            for (i, v) in line.iter_mut().enumerate() {
                let (x, y) = (x0 + i as isize, y0 + j as isize);
                *v = at(x, y) * w00 + at(x + 1, y) * w01 + at(x, y + 1) * w10 + at(x + 1, y + 1) * w11;
            }
        }
    }
}

/// Follows the point `p` of `a` to `b`, from `start`, coarse to fine (Lucas and Kanade's method).
fn follow_point(a: &[Plane<f32>], b: &[Plane<f32>], p: (f32, f32), start: (f32, f32)) -> Option<(f32, f32)> {
    let inside = |x: f32, y: f32, l: &Plane<f32>| x >= 0.0 && y >= 0.0 && x <= (l.width - 1) as f32 && y <= (l.height - 1) as f32;
    let mut moved = (start.0 - p.0, start.1 - p.1);
    if !inside(p.0, p.1, &a[0]) {
        return None;
    }
    let mut wide = [[0.0f32; WIDER]; WIDER];
    let mut there = [[0.0f32; WINDOW]; WINDOW];
    for level in (0..a.len()).rev() {
        let s = 1.0 / (1u32 << level) as f32;
        let (px, py) = (p.0 * s, p.1 * s);
        window(&a[level], px, py, &mut wide);
        let (mut xx, mut yy, mut xy) = (0.0f32, 0.0f32, 0.0f32);
        let mut slopes = [[(0.0f32, 0.0f32); WINDOW]; WINDOW];
        for j in 0..WINDOW {
            for i in 0..WINDOW {
                let gx = (wide[j + 1][i + 2] - wide[j + 1][i]) / 2.0;
                let gy = (wide[j + 2][i + 1] - wide[j][i + 1]) / 2.0;
                slopes[j][i] = (gx, gy);
                xx += gx * gx;
                yy += gy * gy;
                xy += gx * gy;
            }
        }
        let weakest = (xx + yy - ((xx - yy).powi(2) + 4.0 * xy * xy).sqrt()) / (2 * WINDOW * WINDOW) as f32;
        let det = xx * yy - xy * xy;
        if weakest < 0.5 || det <= 0.0 {
            if level == 0 {
                return None;
            }
            continue;
        }
        let (mut x, mut y) = (px + moved.0 * s, py + moved.1 * s);
        for _ in 0..30 {
            if !inside(x, y, &b[level]) {
                break;
            }
            window(&b[level], x, y, &mut there);
            let (mut ex, mut ey) = (0.0f32, 0.0f32);
            for j in 0..WINDOW {
                for i in 0..WINDOW {
                    let d = wide[j + 1][i + 1] - there[j][i];
                    ex += d * slopes[j][i].0;
                    ey += d * slopes[j][i].1;
                }
            }
            let (dx, dy) = ((yy * ex - xy * ey) / det, (xx * ey - xy * ex) / det);
            x += dx;
            y += dy;
            if dx * dx + dy * dy < 1e-4 {
                break;
            }
        }
        if level == 0 {
            return inside(x, y, &b[0]).then_some((x, y));
        }
        moved = ((x - px) / s, (y - py) / s);
    }
    None
}

fn bilinear(p: &Plane<f32>, x: f32, y: f32) -> f32 {
    let (x0, y0) = (x as usize, y as usize);
    let (x1, y1) = ((x0 + 1).min(p.width - 1), (y0 + 1).min(p.height - 1));
    let (fx, fy) = (x - x0 as f32, y - y0 as f32);
    (p.at(x0, y0) * (1.0 - fx) + p.at(x1, y0) * fx) * (1.0 - fy) + (p.at(x0, y1) * (1.0 - fx) + p.at(x1, y1) * fx) * fy
}

fn map(p: &Plane<f32>, f: impl Fn(f32) -> f32 + Sync) -> Plane<f32> {
    Plane { width: p.width, height: p.height, data: p.data.par_iter().map(|&v| f(v)).collect() }
}

/// The photo's brightness (0 to 255), each pixel the mean of `factor` x `factor` of the photo's.
fn small_grey(photo: &Rgb<u8>, factor: usize) -> Plane<f32> {
    let (w, h) = ((photo.width / factor).max(1), (photo.height / factor).max(1));
    let mut out = Plane::new(w, h);
    let scale = 1.0 / (1000 * factor * factor) as f32;
    out.data.par_chunks_mut(w).enumerate().for_each(|(y, line)| {
        for row in 0..factor {
            let row = photo.row(y * factor + row);
            for (v, block) in line.iter_mut().zip(row.chunks_exact(3 * factor)) {
                *v += block.chunks_exact(3).map(|p| 299 * p[0] as u32 + 587 * p[1] as u32 + 114 * p[2] as u32).sum::<u32>() as f32;
            }
        }
        line.iter_mut().for_each(|v| *v *= scale);
    });
    out
}

/// Takes away the brightness around each point and divides by the contrast there.
fn even_out(p: &Plane<f32>, sigma: f32, least: f32) -> Plane<f32> {
    let mean = blur(p, sigma);
    let mut off = Plane { width: p.width, height: p.height, data: Vec::new() };
    off.data = p.data.par_iter().zip(&mean.data).map(|(v, m)| v - m).collect();
    let spread = blur(&map(&off, |v| v * v), sigma);
    off.data.par_iter_mut().zip(&spread.data).for_each(|(v, s)| *v /= s.max(0.0).sqrt() + least);
    off
}

/// Half the size, each pixel the mean of 2 x 2.
fn halve(p: &Plane<f32>) -> Plane<f32> {
    let (w, h) = ((p.width / 2).max(1), (p.height / 2).max(1));
    let mut out = Plane::new(w, h);
    let (sx, sy) = ((p.width > 1) as usize, (p.height > 1) as usize);
    out.data.par_chunks_mut(w).enumerate().for_each(|(y, line)| {
        for (x, v) in line.iter_mut().enumerate() {
            *v = (p.at(2 * x, 2 * y) + p.at(2 * x + sx, 2 * y) + p.at(2 * x, 2 * y + sy) + p.at(2 * x + sx, 2 * y + sy)) / 4.0;
        }
    });
    out
}

/// Half the size, smoothed, with pixel (x, y) at (2x, 2y): the next level of a picture pyramid.
fn half_size(p: &Plane<f32>) -> Plane<f32> {
    let smooth = blur(p, 1.0);
    let (w, h) = (p.width.div_ceil(2), p.height.div_ceil(2));
    let mut out = Plane::new(w, h);
    out.data.par_chunks_mut(w).enumerate().for_each(|(y, line)| {
        for (x, v) in line.iter_mut().enumerate() {
            *v = smooth.at(2 * x, 2 * y);
        }
    });
    out
}

/// A Gaussian blur; a wide one is made of three running means, which take the same time at any width.
pub(crate) fn blur(p: &Plane<f32>, sigma: f32) -> Plane<f32> {
    let across = if sigma < 2.5 {
        let r = (3.0 * sigma).ceil() as usize;
        let mut k: Vec<f32> = (0..=2 * r).map(|i| (-0.5 * ((i as f32 - r as f32) / sigma).powi(2)).exp()).collect();
        let sum: f32 = k.iter().sum();
        k.iter_mut().for_each(|v| *v /= sum);
        Box::new(move |line: &mut [f32], spare: &mut Vec<f32>| {
            // The line with its ends drawn out, so every pixel has all its neighbours.
            spare.clear();
            spare.extend(std::iter::repeat_n(line[0], r));
            spare.extend_from_slice(line);
            spare.extend(std::iter::repeat_n(line[line.len() - 1], r));
            for (v, near) in line.iter_mut().zip(spare.windows(2 * r + 1)) {
                *v = near.iter().zip(&k).map(|(a, b)| a * b).sum();
            }
        }) as Box<dyn Fn(&mut [f32], &mut Vec<f32>) + Sync>
    } else {
        // A mean over r pixels each way spreads by (r^2 + r) / 3; some of the three are a pixel wider.
        let r = (((4.0 * sigma * sigma + 1.0).sqrt() - 1.0) / 2.0).floor();
        let wider = ((3.0 * sigma * sigma - 3.0 * (r * r + r)) / (2.0 * r + 2.0)).round() as usize;
        let radii: [usize; 3] = std::array::from_fn(|i| r as usize + (i < wider) as usize);
        Box::new(move |line: &mut [f32], spare: &mut Vec<f32>| {
            for r in radii {
                spare.clear();
                spare.extend_from_slice(line);
                let n = spare.len();
                let mut sum: f64 = spare[..r.min(n)].iter().map(|&v| v as f64).sum();
                let mut count = r.min(n);
                for (i, v) in line.iter_mut().enumerate() {
                    if i + r < n {
                        sum += spare[i + r] as f64;
                        count += 1;
                    }
                    if i > r {
                        sum -= spare[i - r - 1] as f64;
                        count -= 1;
                    }
                    *v = (sum / count as f64) as f32;
                }
            }
        }) as Box<dyn Fn(&mut [f32], &mut Vec<f32>) + Sync>
    };
    let rows = |mut p: Plane<f32>| {
        let w = p.width;
        p.data.par_chunks_mut(w).for_each_init(Vec::new, |spare, line| across(line, spare));
        p
    };
    turn(&rows(turn(&rows(p.clone()))))
}

/// Rows become columns.
fn turn(p: &Plane<f32>) -> Plane<f32> {
    const BLOCK: usize = 16;
    let mut out = Plane::new(p.height, p.width);
    out.data.par_chunks_mut(p.height * BLOCK).enumerate().for_each(|(b, lines)| {
        for (y, row) in p.data.chunks_exact(p.width).enumerate() {
            for (line, &v) in lines.chunks_exact_mut(p.height).zip(&row[b * BLOCK..]) {
                line[y] = v;
            }
        }
    });
    out
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::warp::warp_cubic;

    pub(crate) const W: usize = 1200;
    pub(crate) const H: usize = 800;

    struct Random(u64);
    impl Random {
        fn next(&mut self) -> f64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 >> 11) as f64 / (1u64 << 53) as f64
        }
    }

    /// Discs of many sizes and shades, over an area larger than the photo.
    pub(crate) fn scene(seed: u64) -> Rgb<u8> {
        let (w, h) = (W + 200, H + 200);
        let mut img = Rgb::new(w, h);
        img.data.fill(90);
        let mut r = Random(seed);
        for _ in 0..2500 {
            let (cx, cy, size) = (r.next() * w as f64, r.next() * h as f64, 3.0 + 30.0 * r.next().powi(3));
            let shade = [r.next(), r.next(), r.next()].map(|v| (25.0 + 180.0 * v) as u8);
            for y in (cy - size).max(0.0) as usize..((cy + size) as usize).min(h) {
                for x in (cx - size).max(0.0) as usize..((cx + size) as usize).min(w) {
                    if distance((x as f64, y as f64), (cx, cy)) < size {
                        img.data[(y * w + x) * 3..][..3].copy_from_slice(&shade);
                    }
                }
            }
        }
        img
    }

    /// The scene through a camera that moved by `t`, `stops` brighter, with noise.
    pub(crate) fn photo(scene: &Rgb<u8>, t: &Homography, stops: f64, noise: f64, seed: u64) -> Rgb<u8> {
        let mut out = Rgb::new(W, H);
        // A point p of the reference is at t(p) in the photo, so the photo at q shows t^-1(q).
        warp_cubic(scene, &Homography::similarity(1.0, 0.0, 100.0, 100.0).after(&t.inverse().unwrap()), &mut out);
        let mut r = Random(seed);
        for v in &mut out.data {
            let light = (*v as f64 / 255.0).powf(2.2) * 2f64.powf(stops);
            *v = (255.0 * light.min(1.0).powf(1.0 / 2.2) + noise * (r.next() + r.next() + r.next() + r.next() - 2.0) * 1.73).round().clamp(0.0, 255.0) as u8;
        }
        out
    }

    pub(crate) fn moved() -> Homography {
        Homography { h: [0.9995, -0.021, 31.4, 0.0205, 1.0008, -22.7, 6.0e-6, -4.0e-6, 1.0] }
    }

    fn worst(a: &Homography, b: &Homography) -> f64 {
        (0..=8).flat_map(|i| (0..=6).map(move |j| (i as f64 * W as f64 / 8.0, j as f64 * H as f64 / 6.0))).map(|p| distance(a.apply(p), b.apply(p))).fold(0.0, f64::max)
    }

    fn reference(scene: &Rgb<u8>) -> Reference {
        Reference::new(Guide::new(&photo(scene, &Homography::identity(), 0.0, 3.0, 5)))
    }

    #[test]
    fn a_moved_photo_is_lined_up() {
        let s = scene(1);
        let r = reference(&s);
        for noise in [0.0, 3.0, 14.0] {
            let m = r.line_up(&Guide::new(&photo(&s, &moved(), 0.0, noise, 7)), None);
            assert_eq!(m.verdict, Verdict::Good, "noise {noise}: {} {}", m.agree, m.alike);
            assert!(worst(&m.transform, &moved()) < 0.6, "noise {noise}: off by {}", worst(&m.transform, &moved()));
        }
    }

    #[test]
    fn exposures_three_stops_apart_are_lined_up() {
        let s = scene(2);
        let r = reference(&s);
        for stops in [-3.0, -1.5, 1.5, 3.0] {
            let m = r.line_up(&Guide::new(&photo(&s, &moved(), stops, 2.0, 8)), None);
            assert_ne!(m.verdict, Verdict::No, "{stops} stops: {} {}", m.agree, m.alike);
            assert!(worst(&m.transform, &moved()) < 1.0, "{stops} stops: off by {}", worst(&m.transform, &moved()));
        }
    }

    #[test]
    fn a_photo_of_something_else_is_refused() {
        let (s, other) = (scene(3), scene(4));
        let m = reference(&s).line_up(&Guide::new(&photo(&other, &Homography::identity(), 0.0, 3.0, 9)), None);
        assert_eq!(m.verdict, Verdict::No, "{} {}", m.agree, m.alike);
        let mut plain = Rgb::new(W, H);
        for level in [0, 128, 255] {
            plain.data.fill(level);
            assert_eq!(reference(&s).line_up(&Guide::new(&plain), None).verdict, Verdict::No, "a plain photo of level {level}");
        }
        assert_eq!(Reference::new(Guide::new(&plain)).line_up(&Guide::new(&plain), None).verdict, Verdict::No);
    }

    #[test]
    fn what_changed_is_marked_and_the_rest_still_fits() {
        let (s, other) = (scene(5), scene(6));
        let mut p = photo(&s, &moved(), 0.0, 3.0, 10);
        let q = photo(&other, &Homography::identity(), 0.0, 3.0, 11);
        // Something else stands in the right third of the photo.
        for y in 0..H {
            p.data[(y * W + W * 2 / 3) * 3..(y + 1) * W * 3].copy_from_slice(&q.data[(y * W + W * 2 / 3) * 3..(y + 1) * W * 3]);
        }
        let m = reference(&s).line_up(&Guide::new(&p), None);
        assert_eq!(m.verdict, Verdict::Partly, "{} {}", m.agree, m.alike);
        assert!(worst(&m.transform, &moved()) < 2.0, "off by {}", worst(&m.transform, &moved()));
        let share = |x0: usize, x1: usize| {
            let judged: Vec<u8> = (0..m.map.height).flat_map(|y| (x0..x1).map(move |x| (x, y))).map(|(x, y)| m.map.at(x, y)).filter(|&v| v != UNKNOWN).collect();
            judged.iter().filter(|&&v| v == SAME).count() as f64 / judged.len() as f64
        };
        let w = m.map.width;
        assert!(share(0, w * 6 / 10) > 0.95, "left: {}", share(0, w * 6 / 10));
        assert!(share(w * 7 / 10, w) < 0.2, "right: {}", share(w * 7 / 10, w));
    }

    /// Stars turning over a landscape that stays: a tripod.
    #[test]
    fn what_moves_in_front_of_a_still_camera_does_not_move_the_photo() {
        let (s, sky) = (scene(8), scene(9));
        let ground = photo(&s, &Homography::identity(), 0.0, 3.0, 12);
        let mut before = photo(&sky, &Homography::identity(), 0.0, 3.0, 13);
        let mut after = photo(&sky, &moved(), 0.0, 3.0, 14);
        let again = photo(&s, &Homography::identity(), 0.0, 3.0, 15);
        for (p, g) in [(&mut before, &ground), (&mut after, &again)] {
            p.data[H * 6 / 10 * W * 3..].copy_from_slice(&g.data[H * 6 / 10 * W * 3..]);
        }
        let m = Reference::new(Guide::new(&before)).line_up(&Guide::new(&after), None);
        assert!(m.still, "{} {}", m.agree, m.alike);
        assert_eq!(m.transform, Homography::identity());
        assert_ne!(m.verdict, Verdict::No);
        // Nothing moved at all, or by less than can be seen.
        let m = reference(&s).line_up(&Guide::new(&again), None);
        assert!(m.still && m.verdict == Verdict::Good);
        // A small movement of the camera is still found.
        let small = Homography::similarity(1.0, 0.0008, 0.4, -0.3);
        let m = reference(&s).line_up(&Guide::new(&photo(&s, &small, 0.0, 3.0, 16)), None);
        assert!(!m.still && worst(&m.transform, &small) < 0.3, "{} off by {}", m.still, worst(&m.transform, &small));
    }

    #[test]
    fn shake_is_noticed_and_exposure_is_not_shake() {
        let s = scene(10);
        let first = photo(&s, &Homography::identity(), 0.0, 1.0, 17);
        let r = Reference::new(Guide::new(&first));
        let d = Detail::new(&r, &first);
        let share = |p: &Rgb<u8>| d.compare(p, &r.line_up(&Guide::new(p), None)).unwrap();
        assert!(share(&photo(&s, &Homography::identity(), 0.0, 1.0, 18)) > 0.9);
        assert!(share(&photo(&s, &Homography::identity(), -1.5, 1.0, 19)) > 0.75);
        // The camera moved 8 pixels sideways while the shutter was open.
        let mut sum = vec![0u32; W * H * 3];
        for k in 0..9 {
            let p = photo(&s, &Homography::similarity(1.0, 0.0, k as f64 - 4.0, 0.0), 0.0, 1.0, 20 + k);
            sum.iter_mut().zip(&p.data).for_each(|(a, &v)| *a += v as u32);
        }
        let shaken = Rgb { width: W, height: H, data: sum.iter().map(|v| (v / 9) as u8).collect() };
assert!(share(&shaken) < BLURRED, "{}", share(&shaken));
    }

    #[test]
    fn a_guide_is_the_same_made_again_from_its_grey() {
        let p = photo(&scene(11), &Homography::identity(), 0.0, 3.0, 30);
        let a = Guide::new(&p);
        assert_eq!((a.grey().width, a.grey().height), Guide::grey_size(W, H));
        let b = Guide::from_grey(W, H, a.grey().clone());
        assert!(a.levels == b.levels && a.soft == b.soft && a.usable == b.usable);
    }

    #[test]
    fn sizes_that_differ_or_are_tiny_are_refused() {
        let s = scene(7);
        let small = Rgb { width: 40, height: 30, data: vec![100; 40 * 30 * 3] };
        assert_eq!(reference(&s).line_up(&Guide::new(&small), None).verdict, Verdict::No);
        assert_eq!(Reference::new(Guide::new(&small)).line_up(&Guide::new(&small), None).verdict, Verdict::No);
        let dot = Rgb { width: 1, height: 1, data: vec![100; 3] };
        assert_eq!(Reference::new(Guide::new(&dot)).line_up(&Guide::new(&dot), None).verdict, Verdict::No);
    }

    #[test]
    fn a_wide_blur_keeps_the_mean_and_spreads_as_a_gaussian() {
        let mut p = Plane::new(201, 101);
        p.data[50 * 201 + 100] = 1.0;
        for sigma in [1.0f32, 4.0, 8.0] {
            let b = blur(&p, sigma);
            let sum: f32 = b.data.iter().sum();
            let spread: f32 = b.data.iter().enumerate().map(|(i, v)| v * ((i % 201) as f32 - 100.0).powi(2)).sum();
            assert!((sum - 1.0).abs() < 1e-3, "{sigma}: {sum}");
            assert!((spread.sqrt() - sigma).abs() < 0.1 * sigma, "{sigma}: {}", spread.sqrt());
        }
    }
}
