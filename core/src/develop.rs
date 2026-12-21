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

use rawler::RawImageData;
use rawler::imgop::develop::{Intermediate, ProcessingStep, RawDevelop};
use rawler::imgop::sensor::SensorType;
use rawler::imgop::xyz::Illuminant;
use rawler::rawimage::{RawImage, RawPhotometricInterpretation};
use rawler::rawsource::RawSource;
use rayon::prelude::*;

use crate::image::Rgb;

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
    let raw = decode(bytes)?;
    let white_balance = white_balance(&raw);
    let image = match Mosaic::of(&raw) {
        Some(mosaic) => demosaic(&mosaic, default_crop(&raw), white_balance),
        None => develop_with_rawler(&raw)?,
    };
    Ok(finish(raw, image, white_balance))
}

/// As [`develop`], always through rawler's develop (PPG demosaic in floats): slower, for comparison.
pub fn develop_with_rawler_only(bytes: &[u8]) -> Result<Developed, String> {
    let raw = decode(bytes)?;
    let image = develop_with_rawler(&raw)?;
    let white_balance = white_balance(&raw);
    Ok(finish(raw, image, white_balance))
}

fn decode(bytes: &[u8]) -> Result<RawImage, String> {
    let source = RawSource::new_from_slice(bytes);
    rawler::decode(&source, &rawler::decoders::RawDecodeParams::default()).map_err(|e| format!("raw: {e}"))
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
/// is taken back out of the result.
pub fn demosaic(m: &Mosaic, crop: Area, white_balance: [f32; 3]) -> Rgb<u16> {
    let crop = crop.within(m.active).unwrap_or(m.active);
    let (w, h) = (crop.width, crop.height);
    let strongest = white_balance.iter().copied().fold(f32::MIN, f32::max).max(f32::MIN_POSITIVE);
    // 1. Levels, white balance (scaled so no colour grows) and a 2-pixel border mirrored from the
    //    active area, into one 16-bit copy.
    let gain: [[f32; 2]; 2] = std::array::from_fn(|r| std::array::from_fn(|c| 65535.0 / (m.white[r][c] - m.black[r][c]) * white_balance[m.pattern[r][c]] / strongest));
    let (pw, ph) = (w + 4, h + 4);
    let mut padded = vec![0u16; pw * ph];
    padded.par_chunks_mut(pw).enumerate().for_each(|(py, row)| {
        let sy = mirror(crop.y as isize + py as isize - 2, m.active.y, m.active.y + m.active.height);
        let line = &m.data[sy * m.width..][..m.width];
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
    fn flat_colour_comes_back_in_every_pattern_and_crop() {
        let colour = [0.20, 0.45, 0.30];
        // What the sensor's whole steps make of it.
        let want: Vec<f64> = colour.iter().map(|v| (v * (WHITE - BLACK)).round() / (WHITE - BLACK) * 65535.0).collect();
        for pattern in PATTERNS {
            let data = sense(|_, _, c| colour[c], 48, 40, pattern);
            let m = mosaic(&data, 48, 40, pattern);
            // Odd and even corners, one crop touching the edge of the active area.
            for crop in [Area { x: 8, y: 8, width: 32, height: 24 }, Area { x: 11, y: 13, width: 21, height: 17 }] {
                let img = demosaic(&m, crop, [2.1, 1.0, 1.6]);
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
        let img = demosaic(&m, crop, [1.0; 3]);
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
            let img = demosaic(&m, crop, [1.0; 3]);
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
        let img = demosaic(&m, m.active, [2.0, 1.0, 1.5]);
        assert_eq!(img.data[(16 * 32 + 16) * 3], 65535);
        assert_eq!(img.data[(10 * 32 + 10) * 3], 0);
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
