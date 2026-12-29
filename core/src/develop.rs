//! Developing a camera raw file to linear RGB for stacking.
//!
//! rawler decodes the file. For the usual Bayer sensors this module does the rest itself, in
//! 16-bit integers and one frame-sized copy: black and white levels, then a demosaic (Malvar, He
//! and Cutler's gradient-corrected linear filter, run on white-balanced values so that it treats
//! the three colours alike), cropped to the camera's default area. That is several times faster
//! than rawler's own develop, which works in 32-bit floats through several full copies. Other
//! sensors (X-Trans, four-colour) still go through rawler's develop.
//!
//! White balance and the camera's colour matrix are not applied to the result but kept for the
//! stacked picture, so a bright star does not clip in one channel before the frames are combined.
//!
//! Hot pixels (sensor pixels that read high whatever light they get) can be found from a few frames
//! of a sequence ([`find_hot_pixels`]) and smoothed over before demosaicing ([`develop_fixing`]). In
//! a stack of the ground they would otherwise stay, as they are in the same place in every frame.

use rawler::RawImageData;
use rawler::imgop::develop::{Intermediate, ProcessingStep, RawDevelop};
use rawler::imgop::sensor::SensorType;
use rawler::imgop::xyz::Illuminant;
use rawler::rawimage::{RawImage, RawPhotometricInterpretation};
use rawler::rawsource::RawSource;
use rayon::prelude::*;
use std::borrow::Cow;

use crate::image::Rgb;
use crate::integrate::variance_line;
use crate::metadata;

/// A developed raw frame.
#[derive(Clone, Debug)]
pub struct Developed {
    /// Linear camera RGB: black is 0 and the sensor's white 65535.
    pub image: Rgb<u16>,
    /// The white balance the camera chose, as multipliers for R, G and B with G = 1.
    pub white_balance: [f32; 3],
    /// From CIE XYZ (D65) to camera RGB, when the camera is known.
    pub xyz_to_camera: Option<[[f32; 3]; 3]>,
    /// EXIF orientation (1 is upright).
    pub orientation: u16,
    pub make: String,
    pub model: String,
}

/// Develops a raw file held in memory.
pub fn develop(bytes: &[u8]) -> Result<Developed, String> {
    develop_fixing(bytes, &HotPixels::default())
}

/// As [`develop`], with `hot` pixels (from [`find_hot_pixels`]) replaced by the median of their
/// nearest pixels of the same colour before demosaicing. Sensors this module does not demosaic
/// itself are developed as they are.
pub fn develop_fixing(bytes: &[u8], hot: &HotPixels) -> Result<Developed, String> {
    let raw = decode(bytes)?;
    let white_balance = white_balance(&raw);
    let image = match Mosaic::of(&raw) {
        Some(mosaic) => demosaic(&mosaic, default_crop(&raw), white_balance, hot),
        None => develop_with_rawler(&raw)?,
    };
    Ok(Developed { orientation: turned(bytes, raw.orientation.to_u16()), ..finish(raw, image, white_balance) })
}

/// As [`develop`], always through rawler's develop (PPG demosaic in floats): slower, for comparison.
pub fn develop_with_rawler_only(bytes: &[u8]) -> Result<Developed, String> {
    let raw = decode(bytes)?;
    let image = develop_with_rawler(&raw)?;
    let white_balance = white_balance(&raw);
    Ok(Developed { orientation: turned(bytes, raw.orientation.to_u16()), ..finish(raw, image, white_balance) })
}

fn decode(bytes: &[u8]) -> Result<RawImage, String> {
    let source = RawSource::new_from_slice(bytes);
    rawler::decode(&source, &rawler::decoders::RawDecodeParams::default()).map_err(|e| format!("raw: {e}"))
}

/// How the camera was held. rawler says upright for every raw file but a DNG, so ask the file's EXIF first.
fn turned(bytes: &[u8], decoded: u16) -> u16 {
    match metadata::shot(bytes).orientation {
        said @ 2..=8 => said,
        _ => decoded,
    }
}

fn white_balance(raw: &RawImage) -> [f32; 3] {
    let wb = raw.wb_coeffs;
    if wb[0].is_finite() && wb[0] > 0.0 && wb[1] > 0.0 && wb[2].is_finite() && wb[2] > 0.0 { [wb[0] / wb[1], 1.0, wb[2] / wb[1]] } else { [1.0; 3] }
}

fn finish(raw: RawImage, image: Rgb<u16>, white_balance: [f32; 3]) -> Developed {
    let xyz_to_camera = raw.color_matrix.get(&Illuminant::D65).filter(|m| m.len() >= 9).map(|m| [[m[0], m[1], m[2]], [m[3], m[4], m[5]], [m[6], m[7], m[8]]]);
    Developed {
        image,
        white_balance,
        xyz_to_camera,
        orientation: raw.orientation.to_u16(),
        make: raw.clean_make,
        model: raw.clean_model,
    }
}

fn develop_with_rawler(raw: &RawImage) -> Result<Rgb<u16>, String> {
    let steps = [ProcessingStep::Rescale, ProcessingStep::Demosaic, ProcessingStep::CropActiveArea, ProcessingStep::CropDefault];
    let developed = RawDevelop::new_with(&steps).develop_intermediate(raw).map_err(|e| format!("raw: {e}"))?;
    let Intermediate::ThreeColor(rgb) = developed else {
        return Err("raw: only colour (RGB) cameras are supported".into());
    };
    let mut image = Rgb::<u16>::new(rgb.width, rgb.height);
    image.data.par_chunks_mut(3).zip(rgb.data.par_iter()).for_each(|(out, px)| {
        for c in 0..3 {
            out[c] = (px[c].clamp(0.0, 1.0) * 65535.0 + 0.5) as u16;
        }
    });
    Ok(image)
}

/// A rectangle of sensor pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Area {
    pub x: usize,
    pub y: usize,
    pub width: usize,
    pub height: usize,
}

impl Area {
    fn of(r: &rawler::imgop::Rect) -> Self {
        Self { x: r.p.x, y: r.p.y, width: r.d.w, height: r.d.h }
    }

    fn within(self, outer: Area) -> Option<Area> {
        let (x0, y0) = (self.x.max(outer.x), self.y.max(outer.y));
        let (x1, y1) = ((self.x + self.width).min(outer.x + outer.width), (self.y + self.height).min(outer.y + outer.height));
        (x1 > x0 && y1 > y0).then_some(Area { x: x0, y: y0, width: x1 - x0, height: y1 - y0 })
    }
}

/// A Bayer sensor's values as decoded, before any processing.
pub struct Mosaic<'a> {
    pub data: &'a [u16],
    pub width: usize,
    pub height: usize,
    /// The colour (0 red, 1 green, 2 blue) of each pixel, by row and column parity.
    pub pattern: [[usize; 2]; 2],
    /// Black and white levels, by row and column parity.
    pub black: [[f32; 2]; 2],
    pub white: [[f32; 2]; 2],
    /// The pixels that saw light; the demosaic reads nothing outside them.
    pub active: Area,
}

impl<'a> Mosaic<'a> {
    /// The mosaic of a decoded raw file, if it is a plain Bayer sensor this module can develop.
    fn of(raw: &'a RawImage) -> Option<Self> {
        let RawPhotometricInterpretation::Cfa(config) = &raw.photometric else { return None };
        let RawImageData::Integer(data) = &raw.data else { return None };
        if raw.cpp != 1 || config.sensor != SensorType::Bayer || !config.cfa.is_rgb() || raw.fuji_rotation_width.is_some() {
            return None;
        }
        if data.len() < raw.width * raw.height || raw.width < 8 || raw.height < 8 {
            return None;
        }
        let pattern: [[usize; 2]; 2] = std::array::from_fn(|r| std::array::from_fn(|c| config.cfa.color_at(r, c)));
        // A 2x2 pattern with one red, two greens and one blue, repeating.
        let repeats = (0..4).all(|r| (0..4).all(|c| config.cfa.color_at(r, c) == pattern[r % 2][c % 2]));
        let mut counts = [0; 3];
        for &c in pattern.iter().flatten() {
            if c > 2 {
                return None;
            }
            counts[c] += 1;
        }
        if !repeats || counts != [1, 2, 1] {
            return None;
        }
        let levels = raw.blacklevel.levels.len();
        if !(levels == 1 || (levels == 4 && raw.blacklevel.width == 2 && raw.blacklevel.height == 2)) || !matches!(raw.whitelevel.0.len(), 1 | 4) {
            return None;
        }
        let (b, w) = (raw.blacklevel.as_bayer_array(), raw.whitelevel.as_bayer_array());
        if (0..4).any(|i| !b[i].is_finite() || !(w[i] > b[i] + 1.0)) {
            return None;
        }
        let by_parity = |a: [f32; 4]| [[a[0], a[1]], [a[2], a[3]]];
        let full = Area { x: 0, y: 0, width: raw.width, height: raw.height };
        let active = raw.active_area.as_ref().map(Area::of).and_then(|a| a.within(full)).unwrap_or(full);
        (active.width >= 8 && active.height >= 8).then_some(Mosaic { data, width: raw.width, height: raw.height, pattern, black: by_parity(b), white: by_parity(w), active })
    }
}

/// The part of the sensor the camera shows: its default crop, else the active area.
fn default_crop(raw: &RawImage) -> Area {
    let full = Area { x: 0, y: 0, width: raw.width, height: raw.height };
    let active = raw.active_area.as_ref().map(Area::of).and_then(|a| a.within(full)).unwrap_or(full);
    raw.crop_area.as_ref().map(Area::of).and_then(|c| c.within(active)).unwrap_or(active)
}

/// `v` mirrored into `lo..hi` about its end pixels, which keeps its parity (so its colour in a
/// Bayer pattern). Only used up to two pixels beyond the ends.
fn mirror(v: isize, lo: usize, hi: usize) -> usize {
    let (lo, hi) = (lo as isize, hi as isize);
    (if v < lo {
        2 * lo - v
    } else if v >= hi {
        2 * (hi - 1) - v
    } else {
        v
    }) as usize
}

/// Demosaics `crop` (in sensor pixels, inside the active area) to linear camera RGB, black 0 and
/// white 65535. `white_balance` (R, G, B multipliers) evens the colours out while demosaicing and
/// is taken back out of the result. `hot` pixels are first replaced by the median of their 8
/// nearest of the same colour.
pub fn demosaic(m: &Mosaic, crop: Area, white_balance: [f32; 3], hot: &HotPixels) -> Rgb<u16> {
    let crop = crop.within(m.active).unwrap_or(m.active);
    let (w, h) = (crop.width, crop.height);
    let strongest = white_balance.iter().copied().fold(f32::MIN, f32::max).max(f32::MIN_POSITIVE);
    // 1. Levels, white balance (scaled so no colour grows) and a 2-pixel border mirrored from the
    //    active area, into one 16-bit copy.
    let gain: [[f32; 2]; 2] = std::array::from_fn(|r| std::array::from_fn(|c| 65535.0 / (m.white[r][c] - m.black[r][c]) * white_balance[m.pattern[r][c]] / strongest));
    let (pw, ph) = (w + 4, h + 4);
    let mut padded = vec![0u16; pw * ph];
    let fixes = hot.fixes(m);
    padded.par_chunks_mut(pw).enumerate().for_each(|(py, row)| {
        let sy = mirror(crop.y as isize + py as isize - 2, m.active.y, m.active.y + m.active.height);
        let start = sy * m.width;
        let mut line = Cow::Borrowed(&m.data[start..][..m.width]);
        let (lo, hi) = (fixes.partition_point(|f| f.0 < start), fixes.partition_point(|f| f.0 < start + m.width));
        for &(i, v) in &fixes[lo..hi] {
            line.to_mut()[i - start] = v;
        }
        let (black, gain) = (m.black[sy & 1], gain[sy & 1]);
        for (px, out) in row.iter_mut().enumerate() {
            let sx = mirror(crop.x as isize + px as isize - 2, m.active.x, m.active.x + m.active.width);
            let p = sx & 1;
            *out = ((line[sx] as f32 - black[p]).max(0.0) * gain[p] + 0.5).min(65535.0) as u16;
        }
    });

    // 2. Malvar-He-Cutler: each missing colour is the average of its nearest pixels, corrected by
    //    how the colour that is there curves (its Laplacian). Kernels in sixteenths.
    let back: [f32; 3] = std::array::from_fn(|c| strongest / white_balance[c] / 16.0);
    let mut out = Rgb::<u16>::new(w, h);
    out.data.par_chunks_mut(w * 3).enumerate().for_each(|(y, row)| {
        let rows: [&[u16]; 5] = std::array::from_fn(|k| &padded[(y + k) * pw..][..pw]);
        let pattern = m.pattern[(crop.y + y) & 1];
        for x in 0..w {
            // Pixel x of the crop is x + 2 of the padded rows.
            let at = |dy: usize, dx: usize| rows[dy][x + dx] as i32;
            let c = at(2, 2);
            let (west, east, north, south) = (at(2, 1), at(2, 3), at(1, 2), at(3, 2));
            let diagonal = at(1, 1) + at(1, 3) + at(3, 1) + at(3, 3);
            let (far_h, far_v) = (at(2, 0) + at(2, 4), at(0, 2) + at(4, 2));
            let colour = pattern[(crop.x + x) & 1];
            let mut v = [0i32; 3];
            if colour == 1 {
                // Green: red or blue from the row on one side, the other from the column.
                let across = pattern[(crop.x + x + 1) & 1];
                v[1] = 16 * c;
                v[across] = 10 * c + 8 * (west + east) - 2 * diagonal - 2 * far_h + far_v;
                v[2 - across] = 10 * c + 8 * (north + south) - 2 * diagonal - 2 * far_v + far_h;
            } else {
                v[colour] = 16 * c;
                v[1] = 8 * c + 4 * (west + east + north + south) - 2 * (far_h + far_v);
                v[2 - colour] = 12 * c + 4 * diagonal - 3 * (far_h + far_v);
            }
            for k in 0..3 {
                row[x * 3 + k] = (v[k] as f32 * back[k] + 0.5).clamp(0.0, 65535.0) as u16;
            }
        }
    });
    out
}

/// Sensor pixels that read high whatever light falls on them (hot and warm pixels), found by
/// [`find_hot_pixels`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HotPixels {
    /// The size of the raw image the positions are in; other sizes are left alone.
    pub width: usize,
    pub height: usize,
    /// Row x width + column of each, in order.
    pub at: Vec<u32>,
}

impl HotPixels {
    pub fn len(&self) -> usize {
        self.at.len()
    }

    pub fn is_empty(&self) -> bool {
        self.at.is_empty()
    }

    /// What to put in place of each hot pixel in `m`'s active area, by position in the raw data: the
    /// median of its 8 nearest of the same colour.
    fn fixes(&self, m: &Mosaic) -> Vec<(usize, u16)> {
        if (self.width, self.height) != (m.width, m.height) {
            return Vec::new();
        }
        let a = m.active;
        self.at
            .iter()
            .map(|&i| (i as usize / m.width, i as usize % m.width))
            .filter(|&(y, x)| (a.y..a.y + a.height).contains(&y) && (a.x..a.x + a.width).contains(&x))
            .map(|(y, x)| {
                let mut v = [0u16; 8];
                let mut k = 0;
                for dy in [-2isize, 0, 2] {
                    for dx in [-2isize, 0, 2] {
                        if (dy, dx) != (0, 0) {
                            v[k] = m.data[mirror(y as isize + dy, a.y, a.y + a.height) * m.width + mirror(x as isize + dx, a.x, a.x + a.width)];
                            k += 1;
                        }
                    }
                }
                v.sort_unstable();
                (y * m.width + x, ((v[3] as u32 + v[4] as u32 + 1) / 2) as u16)
            })
            .collect()
    }
}

/// Finds the hot pixels of a sequence from a few of its raw files, spread through it: the lone
/// spikes of one pixel in their average (see `hot_pixels_in` for the tests). Averaging lowers the
/// noise, so a warm pixel a few standard deviations above its surroundings in each frame, which
/// would stand out in a stack of many, stands out here too. Stars move between the frames and stay
/// spread out in the average. Sensors this module does not demosaic itself have none found.
pub fn find_hot_pixels(raws: &[&[u8]]) -> Result<HotPixels, String> {
    let mut search = HotPixelSearch::default();
    for bytes in raws {
        let raw = decode(bytes)?;
        let Some(m) = Mosaic::of(&raw) else { return Ok(HotPixels::default()) };
        search.add(&m)?;
    }
    Ok(search.finish())
}

/// [`find_hot_pixels`] a frame at a time: the frames' sum and each pixel's brightest value, and
/// the first frame's layout.
#[derive(Default)]
pub struct HotPixelSearch {
    sum: Vec<u32>,
    brightest: Vec<u16>,
    frames: usize,
    layout: Option<(usize, usize, [[usize; 2]; 2], [[f32; 2]; 2], [[f32; 2]; 2], Area)>,
}

impl HotPixelSearch {
    /// Reads one raw at a time so the hot pixel search need not keep several large files in memory.
    /// Returns false for a sensor with no Bayer mosaic.
    pub fn add_raw(&mut self, bytes: &[u8]) -> Result<bool, String> {
        let raw = decode(bytes)?;
        let Some(mosaic) = Mosaic::of(&raw) else { return Ok(false) };
        self.add(&mosaic)?;
        Ok(true)
    }

    /// Adds a frame, the same size as those before it.
    pub fn add(&mut self, m: &Mosaic) -> Result<(), String> {
        let data = &m.data[..m.width * m.height];
        match self.layout {
            None => {
                (self.sum, self.brightest) = (data.iter().map(|&v| v as u32).collect(), data.to_vec());
                self.layout = Some((m.width, m.height, m.pattern, m.black, m.white, m.active));
            }
            Some((w, h, ..)) if (w, h) == (m.width, m.height) => {
                self.sum.par_iter_mut().zip(self.brightest.par_iter_mut()).zip(data.par_iter()).for_each(|((s, b), &v)| {
                    *s += v as u32;
                    *b = (*b).max(v);
                });
            }
            Some(_) => return Err("the raw files are not all the same size".into()),
        }
        self.frames += 1;
        Ok(())
    }

    /// The hot pixels in the frames added.
    pub fn finish(self) -> HotPixels {
        let Some((width, height, pattern, black, white, active)) = self.layout else { return HotPixels::default() };
        let mean = average(&self.sum, self.frames as u32);
        drop(self.sum);
        hot_pixels_in(&Mosaic { data: &mean, width, height, pattern, black, white, active }, Some((&self.brightest, self.frames)))
    }
}

/// `sum` of `n` frames' raw values over `n`, rounded.
fn average(sum: &[u32], n: u32) -> Vec<u16> {
    sum.par_iter().map(|&s| ((s + n / 2) / n) as u16).collect()
}

/// A hot pixel stands at least this many standard deviations above the median of its 8 nearest of
/// the same colour.
const HOT_SIGMA: f32 = 5.0;

/// The pixels of a mosaic (one frame or the average of several) that look hot: a lone spike in
/// one pixel. Each must
/// - stand [`HOT_SIGMA`] standard deviations (for its colour and brightness, see [`CfaNoise`])
///   above the median of its 8 nearest of the same colour, two pixels away, and above the second
///   brightest of them by half as much: the corner of something bright, or a bright line through
///   it, has pixels as bright as itself among them (a hot pixel next to another, or to a star, has
///   one);
/// - have those 8 no brighter than the same colour four pixels away, give or take an eighth of its
///   own excess and the noise: light from a star or a lamp spreads over several pixels, so a
///   coloured light, which barely shows in the other colours, still fails here;
/// - have the 8 pixels touching it (the other colours) dark: in standard deviations above their own
///   surroundings, on average no more than a tenth of its own plus a half, and none more than half
///   of its own plus three.
///
/// A star a few pixels wide fails the last two: its light reaches all the pixels around its peak.
///
/// If `m` is the average of several frames, `brightest` gives each pixel's highest value among
/// them and how many there were. A hot pixel is then also steady: its brightest frame is no further
/// above the average than three and a half standard deviations of one frame, or half its excess
/// (hot pixels warm up through a night). Light in one frame alone, a faint star passing or a cosmic
/// ray, lifts the brightest frame above the average by the excess times one less than the number
/// of frames.
///
/// Pixels within four of the edge of the active area are not looked at.
fn hot_pixels_in(m: &Mosaic, brightest: Option<(&[u16], usize)>) -> HotPixels {
    let (w, a, d) = (m.width, m.active, m.data);
    let mut hot = HotPixels { width: m.width, height: m.height, at: Vec::new() };
    if a.width < 12 || a.height < 12 || m.width * m.height > u32::MAX as usize {
        return hot;
    }
    let noise = CfaNoise::measure(m);
    let level = |y: usize, x: usize, median: f32| median - m.black[y & 1][x & 1];
    hot.at = (a.y + 4..a.y + a.height - 4)
        .into_par_iter()
        .flat_map_iter(|y| {
            let mut found = Vec::new();
            for x in a.x + 4..a.x + a.width - 4 {
                let i = y * w + x;
                let v = d[i];
                // Quickly: brighter than at least three of its four nearest of the same colour.
                if [d[i - 2 * w], d[i + 2 * w], d[i - 2], d[i + 2]].iter().filter(|&&n| n >= v).count() > 1 {
                    continue;
                }
                let (near, second) = median_and_second8(d, i, w);
                let excess = v as f32 - near;
                let sd = noise.sd(m.pattern[y & 1][x & 1], level(y, x, near));
                if excess <= HOT_SIGMA * sd || v as f32 - second as f32 <= excess / 2.0 || near - median16(d, i, w) > excess / 8.0 + sd {
                    continue;
                }
                let z = excess / sd;
                let (mut sum, mut most) = (0f32, f32::MIN);
                for (dy, dx) in [(-1isize, -1isize), (-1, 0), (-1, 1), (0, -1), (0, 1), (1, -1), (1, 0), (1, 1)] {
                    let (ny, nx) = ((y as isize + dy) as usize, (x as isize + dx) as usize);
                    let j = ny * w + nx;
                    let around = median8(d, j, w);
                    let zn = (d[j] as f32 - around) / noise.sd(m.pattern[ny & 1][nx & 1], level(ny, nx, around));
                    (sum, most) = (sum + zn, most.max(zn));
                }
                if sum / 8.0 > z / 10.0 + 0.5 || most > z / 2.0 + 3.0 {
                    continue;
                }
                if let Some((brightest, frames)) = brightest {
                    if brightest[i] as f32 - v as f32 > (3.5 * sd * (frames as f32).sqrt()).max(excess / 2.0) {
                        continue;
                    }
                }
                found.push(i as u32);
            }
            found
        })
        .collect();
    hot
}

/// The median of the 8 pixels of `i`'s colour two away in a row-major mosaic `w` wide.
fn median8(d: &[u16], i: usize, w: usize) -> f32 {
    median_and_second8(d, i, w).0
}

/// [`median8`] and the second brightest of those 8.
fn median_and_second8(d: &[u16], i: usize, w: usize) -> (f32, u16) {
    let mut v = [d[i - 2 * w - 2], d[i - 2 * w], d[i - 2 * w + 2], d[i - 2], d[i + 2], d[i + 2 * w - 2], d[i + 2 * w], d[i + 2 * w + 2]];
    v.sort_unstable();
    ((v[3] as f32 + v[4] as f32) / 2.0, v[6])
}

/// The median of the 16 pixels of `i`'s colour four away.
fn median16(d: &[u16], i: usize, w: usize) -> f32 {
    let mut v = [0u16; 16];
    let mut k = 0;
    for dy in [-4isize, -2, 0, 2, 4] {
        for dx in [-4isize, -2, 0, 2, 4] {
            if dy.abs() == 4 || dx.abs() == 4 {
                v[k] = d[(i as isize + dy * w as isize + dx) as usize];
                k += 1;
            }
        }
    }
    v.sort_unstable();
    (v[7] as f32 + v[8] as f32) / 2.0
}

/// How far a pixel strays from the median of its 8 nearest of the same colour, by brightness, per
/// colour: variance = slope x level + offset, level in raw units above black.
struct CfaNoise {
    slope: [f32; 3],
    offset: [f32; 3],
}

impl CfaNoise {
    fn sd(&self, colour: usize, level: f32) -> f32 {
        (self.slope[colour] * level.max(0.0) + self.offset[colour]).max(1.0).sqrt()
    }

    /// Measured at every 7th row and 3rd column: binned by brightness, each bin's spread from its
    /// median absolute difference (so stars and hot pixels barely count), and a line fitted.
    fn measure(m: &Mosaic) -> CfaNoise {
        const ROW_STEP: usize = 7;
        const COL_STEP: usize = 3;
        const BINS: usize = 128;
        const ENOUGH: usize = 64;
        let (w, a, d) = (m.width, m.active, m.data);
        let rows: Vec<usize> = (a.y + 4..a.y + a.height - 4).step_by(ROW_STEP).collect();
        let samples: Vec<(u8, u8, f32, f32)> = rows
            .par_iter()
            .flat_map_iter(|&y| {
                (a.x + 4..a.x + a.width - 4).step_by(COL_STEP).map(move |x| {
                    let i = y * w + x;
                    let near = median8(d, i, w);
                    let level = (near - m.black[y & 1][x & 1]).max(0.0);
                    // Bins on the square root of the level, as wide as the noise there grows.
                    let bin = ((level.sqrt() * 0.5) as usize).min(BINS - 1);
                    (m.pattern[y & 1][x & 1] as u8, bin as u8, (d[i] as f32 - near).abs(), level)
                })
            })
            .collect();
        let mut bins = vec![vec![Vec::<f32>::new(); BINS]; 3];
        let mut level_sums = [[0f64; BINS]; 3];
        for (c, bin, diff, level) in samples {
            bins[c as usize][bin as usize].push(diff);
            level_sums[c as usize][bin as usize] += level as f64;
        }
        let fits: [(f32, f32); 3] = std::array::from_fn(|c| {
            variance_line(bins[c].iter_mut().enumerate().filter(|(_, diffs)| diffs.len() >= ENOUGH).map(|(bin, diffs)| {
                let mid = diffs.len() / 2;
                let median = *diffs.select_nth_unstable_by(mid, f32::total_cmp).1 as f64;
                (level_sums[c][bin] / diffs.len() as f64, (1.4826 * median).powi(2), diffs.len())
            }))
        });
        CfaNoise { slope: fits.map(|f| f.0), offset: fits.map(|f| f.1) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PATTERNS: [[[usize; 2]; 2]; 4] = [[[0, 1], [1, 2]], [[2, 1], [1, 0]], [[1, 0], [2, 1]], [[1, 2], [0, 1]]];
    const BLACK: f64 = 512.0;
    const WHITE: f64 = 15360.0;

    /// What a sensor with Sony's levels records of `scene` (linear 0..1 by colour).
    fn sense(scene: impl Fn(f64, f64, usize) -> f64, w: usize, h: usize, pattern: [[usize; 2]; 2]) -> Vec<u16> {
        (0..w * h).map(|i| (BLACK + scene((i % w) as f64, (i / w) as f64, pattern[(i / w) & 1][i % w & 1]).clamp(0.0, 1.0) * (WHITE - BLACK)).round() as u16).collect()
    }

    /// With an 8-pixel unused border.
    fn mosaic(data: &[u16], w: usize, h: usize, pattern: [[usize; 2]; 2]) -> Mosaic<'_> {
        Mosaic { data, width: w, height: h, pattern, black: [[BLACK as f32; 2]; 2], white: [[WHITE as f32; 2]; 2], active: Area { x: 8, y: 8, width: w - 16, height: h - 16 } }
    }

    #[test]
    fn a_portrait_raw_file_stays_portrait() {
        // The start of a raw file: a little-endian TIFF whose main directory only has the orientation.
        let held = |turn: u16| {
            let mut file = b"II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0".to_vec();
            file.extend([turn.to_le_bytes(), [0; 2], [0; 2], [0; 2]].concat());
            file
        };
        // rawler decodes such a file as upright.
        assert_eq!([1, 3, 6, 8].map(|turn| turned(&held(turn), 1)), [1, 3, 6, 8]);
        // Without a word in the file, or with nonsense, the decoder's own answer counts.
        assert_eq!((turned(&held(0), 6), turned(&held(9), 6), turned(b"not a raw file", 6)), (6, 6, 6));
    }

    #[test]
    fn flat_colour_comes_back_in_every_pattern_and_crop() {
        let colour = [0.20, 0.45, 0.30];
        // What the sensor's whole steps make of it.
        let want: Vec<f64> = colour.iter().map(|v| (v * (WHITE - BLACK)).round() / (WHITE - BLACK) * 65535.0).collect();
        for pattern in PATTERNS {
            let data = sense(|_, _, c| colour[c], 48, 40, pattern);
            let m = mosaic(&data, 48, 40, pattern);
            // Odd and even corners, one crop touching the edge of the active area.
            for crop in [Area { x: 8, y: 8, width: 32, height: 24 }, Area { x: 11, y: 13, width: 21, height: 17 }] {
                let img = demosaic(&m, crop, [2.1, 1.0, 1.6], &HotPixels::default());
                assert_eq!((img.width, img.height), (crop.width, crop.height));
                for px in img.data.chunks(3) {
                    for c in 0..3 {
                        assert!((px[c] as f64 - want[c]).abs() <= 2.0, "pattern {pattern:?} crop {crop:?}: {px:?} for {want:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn gentle_gradients_come_back_closely() {
        let scene = |x: f64, y: f64, c: usize| 0.3 + 0.25 * ((x / 23.0 + c as f64).sin() * (y / 31.0).cos());
        let data = sense(scene, 96, 80, PATTERNS[0]);
        let m = mosaic(&data, 96, 80, PATTERNS[0]);
        // Two pixels in from the active area: at its very edge the filter can only mirror.
        let crop = Area { x: 10, y: 10, width: 76, height: 60 };
        let img = demosaic(&m, crop, [1.0; 3], &HotPixels::default());
        let mut worst = 0.0f64;
        for y in 0..crop.height {
            for x in 0..crop.width {
                for c in 0..3 {
                    let want = scene((crop.x + x) as f64, (crop.y + y) as f64, c) * 65535.0;
                    worst = worst.max((img.data[(y * crop.width + x) * 3 + c] as f64 - want).abs());
                }
            }
        }
        // Under 0.2% of white.
        assert!(worst < 130.0, "worst error {worst}");
    }

    #[test]
    fn a_star_stays_where_it_is() {
        // A small white star (FWHM 2.4 px) at fractions of a pixel. Its brightness-weighted centre
        // is what alignment measures; red and blue alone, sampled every other pixel, wander more.
        for (sx, sy) in [(30.3, 27.8), (31.5, 28.5), (32.9, 26.1), (31.25, 27.75)] {
            let star = |x: f64, y: f64, _| 0.02 + 0.8 * (-((x - sx).powi(2) + (y - sy).powi(2)) / 2.0).exp();
            let data = sense(star, 64, 56, PATTERNS[0]);
            let m = mosaic(&data, 64, 56, PATTERNS[0]);
            let crop = Area { x: 8, y: 8, width: 48, height: 40 };
            let img = demosaic(&m, crop, [1.0; 3], &HotPixels::default());
            let centre = |weight: [f64; 3]| {
                let (mut sum, mut mx, mut my) = (0.0, 0.0, 0.0);
                for y in 0..crop.height {
                    for x in 0..crop.width {
                        let px = &img.data[(y * crop.width + x) * 3..][..3];
                        let v: f64 = (0..3).map(|c| weight[c] * (px[c] as f64 - 0.02 * 65535.0)).sum::<f64>().max(0.0);
                        sum += v;
                        mx += v * (crop.x + x) as f64;
                        my += v * (crop.y + y) as f64;
                    }
                }
                ((mx / sum - sx).abs(), (my / sum - sy).abs())
            };
            let (ex, ey) = centre([0.25, 0.5, 0.25]);
            assert!(ex < 0.03 && ey < 0.03, "brightness centre off by ({ex:.3}, {ey:.3}) at ({sx}, {sy})");
            for c in 0..3 {
                let mut weight = [0.0; 3];
                weight[c] = 1.0;
                let (ex, ey) = centre(weight);
                assert!(ex < 0.1 && ey < 0.1, "colour {c} centre off by ({ex:.3}, {ey:.3}) at ({sx}, {sy})");
            }
        }
    }

    #[test]
    fn values_beyond_the_levels_are_held_in() {
        // Below black (read noise) and above white (a burnt-out star) stay within 0..65535.
        let mut data = vec![512u16; 32 * 32];
        data[16 * 32 + 16] = 16383;
        data[10 * 32 + 10] = 300;
        let m = Mosaic { active: Area { x: 0, y: 0, width: 32, height: 32 }, ..mosaic(&data, 32, 32, PATTERNS[0]) };
        let img = demosaic(&m, m.active, [2.0, 1.0, 1.5], &HotPixels::default());
        assert_eq!(img.data[(16 * 32 + 16) * 3], 65535);
        assert_eq!(img.data[(10 * 32 + 10) * 3], 0);
    }

    /// Raw read noise and shot noise of the night sky in [`night`], in raw units.
    const NIGHT_SD: f64 = 27.0;

    /// A night on a 240 x 200 RGGB sensor (Sony's levels, 4 raw units per electron, 3 electrons of
    /// read noise): dark sky with 40 stars (FWHM 3 px) moved `shift` px to the right, a white light
    /// (FWHM 2.5 px) and a red one (FWHM 3 px) that stay put, and `hot` pixels (x, y, raw units)
    /// that add to whatever light they get.
    fn night(shift: f64, hot: &[(usize, usize, f64)], seed: u64) -> Vec<u16> {
        use crate::stars::tests::Rng;
        let (w, h) = (240, 200);
        let mut sky = Rng(77);
        let stars: Vec<(f64, f64, f64)> = (0..40).map(|_| (sky.next() * 200.0 + 12.0, sky.next() * 120.0 + 12.0, 0.01 + 0.3 * sky.next().powi(2))).collect();
        let lights = [(60.3, 160.6, 1.06, [0.3, 0.3, 0.3]), (180.5, 170.2, 1.27, [0.4, 0.04, 0.02])];
        let mut noise = Rng(seed);
        (0..w * h)
            .map(|p| {
                let (x, y) = ((p % w) as f64, (p / w) as f64);
                let c = PATTERNS[0][(p / w) & 1][p % w & 1];
                let mut light = 0.01;
                for &(sx, sy, peak) in &stars {
                    light += peak * (-((x - sx - shift).powi(2) + (y - sy).powi(2)) / (2.0 * 1.27f64.powi(2))).exp();
                }
                for &(lx, ly, sigma, colour) in &lights {
                    light += colour[c] * (-((x - lx).powi(2) + (y - ly).powi(2)) / (2.0 * sigma * sigma)).exp();
                }
                let signal = light.min(1.0) * (WHITE - BLACK);
                let mut v = BLACK + signal + (signal / 4.0 + 9.0).sqrt() * 4.0 * noise.normal();
                if let Some(&(_, _, add)) = hot.iter().find(|&&(hx, hy, _)| (hx, hy) == (p % w, p / w)) {
                    v += add;
                }
                v.round().clamp(0.0, 16383.0) as u16
            })
            .collect()
    }

    /// Warm to burnt-out (in standard deviations of the sky's noise), on red, both greens and blue,
    /// in empty sky and between stars' paths.
    fn hot_list() -> Vec<(usize, usize, f64)> {
        [(20, 180, 4.0), (41, 150, 5.0), (90, 183, 15.0), (131, 141, 50.0), (200, 100, 600.0), (150, 60, 4.0), (75, 35, 5.0), (220, 184, 15.0), (110, 171, 4.0), (33, 70, 50.0)]
            .iter()
            .map(|&(x, y, sd)| (x, y, sd * NIGHT_SD))
            .collect()
    }

    #[test]
    fn hot_pixels_are_found_but_not_stars_or_lights() {
        // Five frames, the stars 3 px further each time. A warm pixel 4 standard deviations above the
        // sky in each frame is lost in one frame's noise, but not in the average of five.
        let hot = hot_list();
        let mut search = HotPixelSearch::default();
        for k in 0..5 {
            search.add(&mosaic(&night(3.0 * k as f64, &hot, 100 + k), 240, 200, PATTERNS[0])).unwrap();
        }
        let found = search.finish();
        let mut want: Vec<u32> = hot.iter().map(|&(x, y, _)| (y * 240 + x) as u32).collect();
        want.sort_unstable();
        assert_eq!(found.at, want, "found {:?}", found.at.iter().map(|&i| (i % 240, i / 240)).collect::<Vec<_>>());
        assert_eq!((found.width, found.height), (240, 200));
    }

    #[test]
    fn smoothing_over_hot_pixels_leaves_no_trace() {
        // The same frame (same noise) with and without hot pixels.
        let hot = hot_list();
        let (clean, dirty) = (night(0.0, &[], 5), night(0.0, &hot, 5));
        let crop = Area { x: 8, y: 8, width: 224, height: 184 };
        let at: Vec<u32> = {
            let mut v: Vec<u32> = hot.iter().map(|&(x, y, _)| (y * 240 + x) as u32).collect();
            v.sort_unstable();
            v
        };
        let list = HotPixels { width: 240, height: 200, at };
        let want = demosaic(&mosaic(&clean, 240, 200, PATTERNS[0]), crop, [1.0; 3], &HotPixels::default());
        let kept = demosaic(&mosaic(&dirty, 240, 200, PATTERNS[0]), crop, [1.0; 3], &HotPixels::default());
        let fixed = demosaic(&mosaic(&dirty, 240, 200, PATTERNS[0]), crop, [1.0; 3], &list);
        // The demosaic reaches two pixels; beyond that nothing changes. Within it, the fixed frame is
        // as far from the clean one as a median of eight noisy neighbours is from the true value.
        let unit = 65535.0 / (WHITE - BLACK);
        let (mut worst_kept, mut worst_fixed) = (0f64, 0f64);
        for y in 0..crop.height {
            for x in 0..crop.width {
                let near = hot.iter().any(|&(hx, hy, _)| (hx as isize - (crop.x + x) as isize).abs() <= 2 && (hy as isize - (crop.y + y) as isize).abs() <= 2);
                for c in 0..3 {
                    let i = (y * crop.width + x) * 3 + c;
                    let (a, b, f) = (want.data[i] as f64, kept.data[i] as f64, fixed.data[i] as f64);
                    if near {
                        worst_kept = worst_kept.max((b - a).abs());
                        worst_fixed = worst_fixed.max((f - a).abs());
                    } else {
                        assert_eq!(f, a, "changed at ({x}, {y}) away from any hot pixel");
                    }
                }
            }
        }
        assert!(worst_fixed < 4.0 * NIGHT_SD * unit, "off by up to {:.1} sd once fixed", worst_fixed / (NIGHT_SD * unit));
        assert!(worst_kept > 100.0 * NIGHT_SD * unit);
    }

    #[test]
    fn mirroring_keeps_the_colour() {
        for v in -2isize..12 {
            let m = mirror(v, 2, 10);
            assert!((2..10).contains(&m));
            assert_eq!(m as isize % 2, v.rem_euclid(2));
        }
    }
}
