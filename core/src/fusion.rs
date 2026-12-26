//! Merging photos of different exposures into one picture that shows both the bright and the dark
//! parts well: exposure fusion (Mertens, Kautz and Van Reeth, 2007).
//!
//! Each photo counts at each place by how good it is there: how much detail and colour it has, and how
//! far it is from black and from blown out. The photos are mixed in a pyramid, coarse shapes and fine
//! detail apart, so that no seams show where one photo takes over from another. There is no in-between
//! HDR picture and no tone mapping: the result is made of the photos' own colours.
//!
//! Two things differ from the paper, which mixes all exposures alike and turns skies near the sun dark
//! grey and shadows pale. The first photo, the normal exposure, sets the look: the others count half as
//! much for each stop they are away from it, so they are used where it shows too little. And each is
//! brought a little towards its brightness, so that a bright sky stays bright.
//!
//! Photos are added one at a time, each into a running weighted mean of every level, so the memory
//! needed is the same for three photos as for thirty: about 13 bytes per pixel, and 10 more while a
//! photo is added.

use rayon::prelude::*;

use crate::image::{Plane, Rgb};

/// Values are kept as 16-bit whole numbers, in steps of 1/64 of an 8-bit level.
const STEPS: f32 = 64.0;
/// The pyramid ends when the shorter side is below this.
const COARSEST: usize = 16;
/// Between these brightnesses (0 to 1, of the brightest colour) a photo goes from black to good, and from
/// good to blown out. Both are wide, so that one photo hands over to the next slowly in a sky or in shade.
const DARK: (f32, f32) = (0.02, 0.45);
const BLOWN: (f32, f32) = (0.5, 1.0);
/// What a photo counts for each stop it is away from the first, compared with that.
const PER_STOP: f32 = 0.5;
/// How much of its difference in brightness from the first is taken off a photo.
const TOWARDS_FIRST: f32 = 0.25;
/// The longer side of the small copies that the difference in exposure is measured on.
const MEASURE_SIDE: usize = 512;
/// Added to detail and to colour, so that flat or grey places go to the photo that is best exposed there
/// rather than to all alike.
const LEAST_DETAIL: f32 = 0.01;
const LEAST_COLOUR: f32 = 0.05;
/// Every photo counts this much everywhere, for places where all are black or blown out.
const LEAST: f32 = 1e-6;

struct Level {
    width: usize,
    height: usize,
    /// The weighted mean of the photos' values at this level, RGB.
    mean: Vec<i16>,
    /// The sum of the weights.
    weight: Vec<f32>,
}

pub(crate) struct Fusion {
    levels: Vec<Level>,
    /// The first photo's brightness, in small ([`brightness`]).
    first: Option<Vec<f32>>,
}

/// Rows of an RGB or one-channel picture, whatever its samples are stored as.
trait Rows: Sync {
    fn size(&self) -> (usize, usize);
    fn add_row(&self, y: usize, times: f32, out: &mut [f32]);
}

struct Samples<'a, T> {
    width: usize,
    height: usize,
    channels: usize,
    unit: f32,
    data: &'a [T],
}

impl<T: Copy + Into<f32> + Sync> Rows for Samples<'_, T> {
    fn size(&self) -> (usize, usize) {
        (self.width, self.height)
    }

    fn add_row(&self, y: usize, times: f32, out: &mut [f32]) {
        let n = self.width * self.channels;
        let times = times * self.unit;
        out.iter_mut().zip(&self.data[y * n..(y + 1) * n]).for_each(|(o, &v)| *o += times * v.into());
    }
}

/// A photo with each value changed as `table` says.
struct Changed<'a> {
    photo: &'a Rgb<u8>,
    table: [f32; 256],
}

impl Rows for Changed<'_> {
    fn size(&self) -> (usize, usize) {
        (self.photo.width, self.photo.height)
    }

    fn add_row(&self, y: usize, times: f32, out: &mut [f32]) {
        out.iter_mut().zip(self.photo.row(y)).for_each(|(o, &v)| *o += times * self.table[v as usize]);
    }
}

/// `i` steps from the start of a line of `n`, turned back at its ends (not repeating the last one).
fn mirrored(i: isize, n: usize) -> usize {
    let n = n as isize;
    let i = if i < 0 { -i } else { i };
    let i = if i >= n { 2 * (n - 1) - i } else { i };
    i.clamp(0, n - 1) as usize
}

/// Half the size, smoothed first (1 4 6 4 1).
fn smaller<T: Copy + Default + Send>(source: &impl Rows, channels: usize, keep: impl Fn(f32) -> T + Sync) -> (usize, usize, Vec<T>) {
    let (w, h) = source.size();
    let (nw, nh) = (w.div_ceil(2), h.div_ceil(2));
    let taps = [1.0 / 16.0, 4.0 / 16.0, 6.0 / 16.0, 4.0 / 16.0, 1.0 / 16.0f32];
    let mut out = vec![T::default(); nw * nh * channels];
    out.par_chunks_mut(nw * channels).enumerate().for_each_init(Vec::new, |line, (y, row)| {
        line.clear();
        line.resize(w * channels, 0.0f32);
        for (k, &t) in taps.iter().enumerate() {
            source.add_row(mirrored(2 * y as isize + k as isize - 2, h), t, line);
        }
        for (x, px) in row.chunks_exact_mut(channels).enumerate() {
            let near: [usize; 5] = std::array::from_fn(|k| mirrored((2 * x + k) as isize - 2, w) * channels);
            for (c, v) in px.iter_mut().enumerate() {
                *v = keep((0..5).map(|k| taps[k] * line[near[k] + c]).sum());
            }
        }
    });
    (nw, nh, out)
}

/// Writes row `y` of `source` made twice as large (to `width`), smoothly, into `out`.
fn larger_row(source: &impl Rows, y: usize, width: usize, out: &mut [f32], line: &mut Vec<f32>) {
    let (w, h) = source.size();
    line.clear();
    line.resize(w * 3, 0.0);
    let k = y / 2;
    let next = (k + 1).min(h - 1);
    if y.is_multiple_of(2) {
        source.add_row(k.saturating_sub(1), 0.125, line);
        source.add_row(k, 0.75, line);
        source.add_row(next, 0.125, line);
    } else {
        source.add_row(k, 0.5, line);
        source.add_row(next, 0.5, line);
    }
    for x in 0..width {
        let k = x / 2;
        let next = (k + 1).min(w - 1);
        for c in 0..3 {
            out[x * 3 + c] = if x % 2 == 0 {
                0.125 * (line[k.saturating_sub(1) * 3 + c] + line[next * 3 + c]) + 0.75 * line[k * 3 + c]
            } else {
                0.5 * (line[k * 3 + c] + line[next * 3 + c])
            };
        }
    }
}

fn whole(v: f32) -> i16 {
    (v * STEPS).round().clamp(-32768.0, 32767.0) as i16
}

/// How many pixels wide and high the blocks are that [`brightness`] averages.
fn block(width: usize, height: usize) -> usize {
    width.max(height).div_ceil(MEASURE_SIDE).max(1)
}

/// How many values [`brightness`] gives.
fn blocks(width: usize, height: usize) -> usize {
    let size = block(width, height);
    (width / size).max(1) * (height / size).max(1)
}

/// The photo's brightness (0 to 255) in small, row by row; 0 where part of a block is not `inside`.
fn brightness(photo: &Rgb<u8>, inside: Option<&[bool]>) -> Vec<f32> {
    let size = block(photo.width, photo.height);
    let (w, h) = ((photo.width / size).max(1), (photo.height / size).max(1));
    let (bw, bh) = (size.min(photo.width), size.min(photo.height));
    let mut out = vec![0.0f32; w * h];
    out.par_chunks_mut(w).enumerate().for_each(|(y, line)| {
        for (x, v) in line.iter_mut().enumerate() {
            let rows = || (y * bh..(y + 1) * bh).map(|r| r * photo.width + x * bw);
            if inside.is_some_and(|i| rows().any(|at| i[at..at + bw].contains(&false))) {
                continue;
            }
            let sum: f32 = rows().flat_map(|at| photo.data[at * 3..(at + bw) * 3].chunks_exact(3)).map(|p| 0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32).sum();
            *v = sum / (bw * bh) as f32;
        }
    });
    out
}

/// How many stops more light a photo got than the first, measured on their brightness in small where
/// neither is near black or blown out.
fn stops(first: &[f32], photo: &[f32]) -> f32 {
    let good = 12.0..240.0;
    let mut apart: Vec<f32> = first.iter().zip(photo).filter(|(a, b)| good.contains(*a) && good.contains(*b)).map(|(a, b)| 2.2 * (b / a).log2()).collect();
    if apart.len() * 100 >= first.len().max(100) {
        let half = apart.len() / 2;
        return *apart.select_nth_unstable_by(half, f32::total_cmp).1;
    }
    // Nothing shows well in both: they are far apart, one way or the other.
    let sum = |v: &[f32]| v.iter().sum::<f32>();
    match sum(photo).total_cmp(&sum(first)) {
        std::cmp::Ordering::Less => -4.0,
        std::cmp::Ordering::Equal => 0.0,
        std::cmp::Ordering::Greater => 4.0,
    }
}

/// From 0 at `from.0` to 1 at `from.1`, smoothly.
fn ramp(v: f32, from: (f32, f32)) -> f32 {
    let t = ((v - from.0) / (from.1 - from.0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// How much a photo that got `stops` more light than the first counts at each pixel. `inside` says where a
/// lined-up photo reaches, and `trust` (any size, 0 to 1) how much it is to count there besides.
fn weights(photo: &Rgb<u8>, stops: f32, inside: Option<&[bool]>, trust: Option<&Plane<f32>>) -> Vec<f32> {
    let (w, h) = (photo.width, photo.height);
    let near = PER_STOP.powf(stops.abs());
    let exposed: Vec<f32> = (0..256).map(|v| v as f32 / 255.0).map(|v| near * ramp(v, DARK) * (1.0 - ramp(v, BLOWN))).collect();
    let grey = |p: &[u8]| (0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32) / 255.0;
    let mut out = vec![0.0f32; w * h];
    out.par_chunks_mut(w).enumerate().for_each(|(y, line)| {
        let greys = |y: usize| photo.row(y).chunks_exact(3).map(grey).collect::<Vec<f32>>();
        let (above, here, below) = (greys(mirrored(y as isize - 1, h)), greys(y), greys(mirrored(y as isize + 1, h)));
        for (x, (v, p)) in line.iter_mut().zip(photo.row(y).chunks_exact(3)).enumerate() {
            if inside.is_some_and(|i| !i[y * w + x]) {
                continue;
            }
            let (left, right) = (here[mirrored(x as isize - 1, w)], here[mirrored(x as isize + 1, w)]);
            let detail = (above[x] + below[x] + left + right - 4.0 * here[x]).abs();
            let [r, g, b] = [p[0], p[1], p[2]].map(|v| v as f32 / 255.0);
            let mean = (r + g + b) / 3.0;
            let colour = ((r - mean).powi(2) + (g - mean).powi(2) + (b - mean).powi(2)).sqrt();
            let exposed = exposed[p[0].max(p[1]).max(p[2]) as usize];
            *v = (detail + LEAST_DETAIL) * (colour + LEAST_COLOUR) * exposed + LEAST;
        }
        if let Some(t) = trust {
            let (sx, sy) = (t.width as f32 / w as f32, t.height as f32 / h as f32);
            let fy = ((y as f32 + 0.5) * sy - 0.5).clamp(0.0, (t.height - 1) as f32);
            let (y0, y1) = (fy as usize, (fy as usize + 1).min(t.height - 1));
            let fy = fy - y0 as f32;
            for (x, v) in line.iter_mut().enumerate() {
                let fx = ((x as f32 + 0.5) * sx - 0.5).clamp(0.0, (t.width - 1) as f32);
                let (x0, x1) = (fx as usize, (fx as usize + 1).min(t.width - 1));
                let fx = fx - x0 as f32;
                let top = t.at(x0, y0) * (1.0 - fx) + t.at(x1, y0) * fx;
                let bottom = t.at(x0, y1) * (1.0 - fx) + t.at(x1, y1) * fx;
                *v *= top * (1.0 - fy) + bottom * fy;
            }
        }
    });
    out
}

impl Fusion {
    pub(crate) fn new(width: usize, height: usize) -> Fusion {
        let mut levels = Vec::new();
        let (mut w, mut h) = (width, height);
        loop {
            levels.push(Level { width: w, height: h, mean: vec![0; w * h * 3], weight: vec![0.0; w * h] });
            if w.min(h) < 2 * COARSEST {
                return Fusion { levels, first: None };
            }
            (w, h) = (w.div_ceil(2), h.div_ceil(2));
        }
    }

    /// Adds a photo of the picture's size, the normal exposure first; see [`weights`] for the rest.
    pub(crate) fn add(&mut self, photo: &Rgb<u8>, inside: Option<&[bool]>, trust: Option<&Plane<f32>>) {
        let small = brightness(photo, inside);
        let stops = self.first.as_ref().map_or(0.0, |first| stops(first, &small));
        self.first.get_or_insert(small);
        let mut weight = weights(photo, stops, inside, trust);
        let gain = 2f32.powf(-stops * TOWARDS_FIRST / 2.2);
        let first = Changed { photo, table: std::array::from_fn(|v| (v as f32 * gain).min(255.0)) };
        let mut rest: Vec<i16> = Vec::new();
        for i in 0..self.levels.len() {
            let last = i + 1 == self.levels.len();
            let (w, h) = (self.levels[i].width, self.levels[i].height);
            let level = &mut self.levels[i];
            if i == 0 {
                rest = level.add(&first, &weight, last);
            } else {
                let here = Samples { width: w, height: h, channels: 3, unit: 1.0 / STEPS, data: &rest };
                rest = level.add(&here, &weight, last);
            }
            if !last {
                weight = smaller(&Samples { width: w, height: h, channels: 1, unit: 1.0, data: &weight }, 1, |v| v).2;
            }
        }
    }

    /// The picture at level `i`, given the picture at the level below it, each value (in 8-bit levels, with
    /// fractions) as `value` makes it.
    fn build<T: Copy + Default + Send>(&self, i: usize, below: &[i16], value: impl Fn(f32) -> T + Sync) -> Vec<T> {
        let level = &self.levels[i];
        let n = level.width * 3;
        let mut out = vec![T::default(); n * level.height];
        out.par_chunks_mut(n).enumerate().for_each_init(
            || (vec![0.0f32; n], Vec::new()),
            |(sum, line), (y, row)| {
                match self.levels.get(i + 1) {
                    Some(b) => larger_row(&Samples { width: b.width, height: b.height, channels: 3, unit: 1.0 / STEPS, data: below }, y, level.width, sum, line),
                    None => sum.fill(0.0),
                }
                let mean = &level.mean[y * n..(y + 1) * n];
                row.iter_mut().zip(sum.iter()).zip(mean).for_each(|((o, &s), &m)| *o = value(s + m as f32 / STEPS));
            },
        );
        out
    }

    pub(crate) fn picture<T: Copy + Default + Send>(&self, to: usize, value: impl Fn(f32) -> T + Sync) -> Rgb<T> {
        let mut below = Vec::new();
        for i in (to + 1..self.levels.len()).rev() {
            below = self.build(i, &below, whole);
        }
        Rgb { width: self.levels[to].width, height: self.levels[to].height, data: self.build(to, &below, value) }
    }

    pub(crate) fn result_u8(&self) -> Rgb<u8> {
        self.picture(0, |v| (v + 0.5).clamp(0.0, 255.0) as u8)
    }

    pub(crate) fn result_u16(&self) -> Rgb<u16> {
        self.picture(0, |v| (v * 257.0 + 0.5).clamp(0.0, 65535.0) as u16)
    }

    /// A small copy, its longer side at least `side` pixels unless the picture is smaller, and less than
    /// twice that.
    pub(crate) fn small(&self, side: usize) -> Rgb<u8> {
        let level = self.levels.iter().rposition(|l| l.width.max(l.height) >= side).unwrap_or(0);
        self.picture(level, |v| (v + 0.5).clamp(0.0, 255.0) as u8)
    }

    /// Everything it holds, for a checkpoint, and back.
    pub(crate) fn write(&self, out: &mut impl std::io::Write) -> std::io::Result<()> {
        out.write_all(&[self.first.is_some() as u8])?;
        out.write_all(&self.first.iter().flatten().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>())?;
        for level in &self.levels {
            for part in level.mean.chunks(1 << 16) {
                out.write_all(&part.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>())?;
            }
            for part in level.weight.chunks(1 << 16) {
                out.write_all(&part.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>())?;
            }
        }
        Ok(())
    }

    pub(crate) fn read(width: usize, height: usize, from: &mut impl std::io::Read) -> std::io::Result<Fusion> {
        let mut fusion = Fusion::new(width, height);
        let mut started = [0u8];
        from.read_exact(&mut started)?;
        if started[0] != 0 {
            let mut bytes = vec![0u8; blocks(width, height) * 4];
            from.read_exact(&mut bytes)?;
            fusion.first = Some(bytes.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect());
        }
        for level in &mut fusion.levels {
            let mut bytes = vec![0u8; level.mean.len() * 2];
            from.read_exact(&mut bytes)?;
            level.mean.iter_mut().zip(bytes.chunks_exact(2)).for_each(|(v, b)| *v = i16::from_le_bytes([b[0], b[1]]));
            let mut bytes = vec![0u8; level.weight.len() * 4];
            from.read_exact(&mut bytes)?;
            level.weight.iter_mut().zip(bytes.chunks_exact(4)).for_each(|(v, b)| *v = f32::from_le_bytes([b[0], b[1], b[2], b[3]]));
        }
        Ok(fusion)
    }
}

impl Level {
    /// Takes in the photo's part at this level: what is lost by halving it, or all that is left at the last
    /// level. Returns the photo at half the size (nothing after the last level).
    fn add(&mut self, photo: &impl Rows, weight: &[f32], last: bool) -> Vec<i16> {
        let (w, n) = (self.width, self.width * 3);
        let (hw, hh, half) = if last { (0, 0, Vec::new()) } else { smaller(photo, 3, whole) };
        let below = Samples { width: hw, height: hh, channels: 3, unit: 1.0 / STEPS, data: &half };
        let rows = self.mean.par_chunks_mut(n).zip(self.weight.par_chunks_mut(w)).zip(weight.par_chunks(w));
        rows.enumerate().for_each_init(
            || (vec![0.0f32; n], vec![0.0f32; n], Vec::new()),
            |(here, coarse, line), (y, ((mean, sum), weight))| {
                here.fill(0.0);
                photo.add_row(y, 1.0, here);
                if !last {
                    larger_row(&below, y, w, coarse, line);
                    here.iter_mut().zip(coarse.iter()).for_each(|(h, &c)| *h -= c);
                }
                for x in 0..w {
                    if weight[x] <= 0.0 {
                        continue;
                    }
                    sum[x] += weight[x];
                    let share = weight[x] / sum[x];
                    for c in x * 3..x * 3 + 3 {
                        let m = mean[c] as f32 / STEPS;
                        mean[c] = whole(m + (here[c] - m) * share);
                    }
                }
            },
        );
        half
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(w: usize, h: usize, f: impl Fn(usize, usize) -> [u8; 3]) -> Rgb<u8> {
        Rgb { width: w, height: h, data: (0..w * h).flat_map(|i| f(i % w, i / w)).collect() }
    }

    fn scene(x: usize, y: usize) -> [u8; 3] {
        let v = 60 + (x * 7 + y * 13) % 120;
        [v as u8, (v / 2 + 40) as u8, (200 - v) as u8]
    }

    #[test]
    fn one_photo_comes_back_as_it_was() {
        for (w, h) in [(97, 61), (64, 200), (5, 3), (1, 1)] {
            let p = picture(w, h, scene);
            let mut f = Fusion::new(w, h);
            f.add(&p, None, None);
            f.add(&p, None, None);
            let back = f.result_u8();
            assert!(back.data.iter().zip(&p.data).all(|(&a, &b)| a.abs_diff(b) <= 1), "{w}x{h}");
            let fine = f.result_u16();
            assert!(fine.data.iter().zip(&p.data).all(|(&a, &b)| (a as i32 - b as i32 * 257).abs() <= 130), "{w}x{h}");
        }
    }

    /// The left half too dark in one photo, the right half blown out in the other.
    fn bracket() -> (Rgb<u8>, Rgb<u8>) {
        (shot(-1.5), shot(2.5))
    }

    fn shot(stops: f64) -> Rgb<u8> {
        let light = |x: usize, y: usize| (if x < 200 { 0.04 } else { 0.9 }) * (1.0 + 0.5 * ((x / 3 + y / 3) % 2) as f64);
        picture(400, 200, move |x, y| {
            let v = |tint: f64| (255.0 * (light(x, y) * tint * 2f64.powf(stops)).min(1.0).powf(1.0 / 2.2)) as u8;
            [v(1.0), v(0.8), v(0.6)]
        })
    }

    /// How much neighbouring squares differ in the middle of each half.
    fn contrast(p: &Rgb<u8>, x0: usize) -> f64 {
        let at = |x: usize, y: usize| p.data[(y * p.width + x) * 3 + 1] as f64;
        (0..20).flat_map(|i| (0..20).map(move |j| (x0 + 3 * i + 1, 60 + 3 * j + 1))).map(|(x, y)| (at(x, y) - at(x + 3, y)).abs()).sum::<f64>() / 400.0
    }

    #[test]
    fn each_part_comes_from_the_photo_that_shows_it() {
        let (dark, bright) = bracket();
        assert!(contrast(&bright, 300) < 1.0, "the bright photo is blown out on the right");
        assert!(contrast(&dark, 70) < 0.6 * contrast(&bright, 70), "the dark one shows little on the left");
        // A pair, the brighter first, and a set around a normal exposure.
        for photos in [vec![&bright, &dark], vec![&shot(0.5), &dark, &bright]] {
            let mut f = Fusion::new(400, 200);
            photos.iter().for_each(|p| f.add(p, None, None));
            let merged = f.result_u8();
            let (left, right) = (contrast(&merged, 70) / contrast(photos[0], 70), contrast(&merged, 300) / contrast(&dark, 300));
            assert!(left > 0.9 && right > 0.75, "{} photos: {left} on the left, {right} on the right", photos.len());
            // And the bright half is still the brighter one.
            let mean = |x0: usize| (x0..x0 + 100).map(|x| merged.data[(100 * 400 + x) * 3 + 1] as f64).sum::<f64>() / 100.0;
            assert!(mean(250) > mean(50) + 20.0, "{} and {}", mean(50), mean(250));
        }
    }

    #[test]
    fn exposures_are_measured_on_the_pictures() {
        let light = |x: usize, y: usize| 0.02 * 40f64.powf(((x * 3 + y * 5) % 97) as f64 / 97.0);
        let shot = |stops: f64| picture(1200, 300, move |x, y| [(255.0 * (light(x / 8, y / 8) * 2f64.powf(stops)).min(1.0).powf(1.0 / 2.2)) as u8; 3]);
        let first = brightness(&shot(0.0), None);
        assert_eq!(first.len(), blocks(1200, 300));
        for s in [-3.3, -1.7, 0.0, 0.7, 1.7, 3.3] {
            let measured = stops(&first, &brightness(&shot(s), None));
            assert!((measured as f64 - s).abs() < 0.2, "{measured} for {s}");
        }
        // Too far apart to measure.
        assert_eq!(stops(&first, &brightness(&shot(-14.0), None)), -4.0);
        assert_eq!(stops(&first, &brightness(&shot(14.0), None)), 4.0);
        // Where a photo does not reach, it says nothing.
        assert!(brightness(&shot(0.0), Some(&[false; 1200 * 300])).iter().all(|&v| v == 0.0));
    }

    #[test]
    fn a_photo_counts_only_where_it_reaches_and_is_trusted() {
        let base = picture(256, 128, scene);
        let other = picture(256, 128, |x, y| scene(x + 5, y + 9).map(|v| 255 - v));
        let far = |a: &Rgb<u8>, x0: usize, x1: usize| {
            (0..128).flat_map(|y| (x0..x1).map(move |x| (y * 256 + x) * 3)).map(|i| a.data[i].abs_diff(base.data[i])).max().unwrap()
        };
        let inside: Vec<bool> = (0..256 * 128).map(|i| i % 256 < 128).collect();
        let mut f = Fusion::new(256, 128);
        f.add(&base, None, None);
        f.add(&other, Some(&inside), None);
        assert!(far(&f.result_u8(), 0, 100) > 40);
        assert!(far(&f.result_u8(), 250, 256) <= 12, "{}", far(&f.result_u8(), 250, 256));
        let trust = Plane { width: 8, height: 4, data: vec![0.0; 32] };
        let mut f = Fusion::new(256, 128);
        f.add(&base, None, None);
        f.add(&other, None, Some(&trust));
        assert!(far(&f.result_u8(), 0, 256) <= 1);
    }

    #[test]
    fn small_copies_and_checkpoints() {
        let (dark, bright) = bracket();
        let mut f = Fusion::new(400, 200);
        f.add(&dark, None, None);
        let mut saved = Vec::new();
        f.write(&mut saved).unwrap();
        let mut g = Fusion::read(400, 200, &mut saved.as_slice()).unwrap();
        f.add(&bright, None, None);
        g.add(&bright, None, None);
        assert_eq!(f.result_u16(), g.result_u16());
        let small = f.small(150);
        assert_eq!((small.width, small.height), (200, 100));
        let mean = |p: &Rgb<u8>| p.data.iter().map(|&v| v as f64).sum::<f64>() / p.data.len() as f64;
        assert!((mean(&small) - mean(&f.result_u8())).abs() < 2.0);
        assert!(Fusion::read(400, 200, &mut &saved[..100]).is_err());
    }
}
