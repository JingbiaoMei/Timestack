//! Video of a stack as it grows: after each photo, the stack so far becomes one video frame, scaled to
//! the video size and turned into YUV 4:2:0, the form phone video encoders take. A frame can also be
//! made from the photo itself, for a plain time lapse beside the stack.
//!
//! The stack is scaled down from full resolution each time (not stacked at video size), so trails stay
//! as bright and thin as in the finished picture. A video carries no colour profile, so photos in other
//! colours than sRGB, such as Display P3, are converted.

use rayon::prelude::*;

use crate::image::Rgb;
use crate::profile::ToSrgb;

/// What a video frame can be made from: a stack so far, or a photo as it is.
pub trait Levels: Sync {
    /// The width and height; `None` while there is nothing to show.
    fn levels_size(&self) -> Option<(usize, usize)>;

    /// Adds `weight` times row `y`, columns `x0..x1`, to `out` (RGB, as levels from 0 to 255 with
    /// fractions).
    fn add_row_levels(&self, y: usize, x0: usize, x1: usize, weight: f32, out: &mut [f32]);
}

impl Levels for Rgb<u8> {
    fn levels_size(&self) -> Option<(usize, usize)> {
        Some((self.width, self.height))
    }

    fn add_row_levels(&self, y: usize, x0: usize, x1: usize, weight: f32, out: &mut [f32]) {
        let row = y * self.width;
        out.iter_mut().zip(&self.data[(row + x0) * 3..(row + x1) * 3]).for_each(|(o, &v)| *o += weight * v as f32);
    }
}

/// One video frame: full-size Y, then U and V at half the width and height (BT.709, limited range,
/// chroma centred between the four pixels it covers).
#[derive(Clone, Debug, PartialEq)]
pub struct Yuv420 {
    pub width: usize,
    pub height: usize,
    pub y: Vec<u8>,
    pub u: Vec<u8>,
    pub v: Vec<u8>,
}

/// The video size for frames of `width` x `height` pixels.
///
/// The shorter side is `short_side` (2160 for 4K, 1080 for HD), or the frames' own if they are smaller:
/// frames are never enlarged. The longer side keeps the frames' shape up to 16:9; wider frames are
/// cropped to 16:9. The longer side is rounded down to a multiple of 16 and the shorter one to an even
/// number, as video encoders like, so frames may lose a sliver at the edges. Portrait frames give a
/// portrait video. `None` if the frames are under 16 pixels.
pub fn video_size(width: usize, height: usize, short_side: usize) -> Option<(usize, usize)> {
    let (long, short) = (width.max(height), width.min(height));
    let s = short_side.min(short) & !1;
    if s < 16 {
        return None;
    }
    let l = (s as f64 * long as f64 / short as f64).min(s as f64 * 16.0 / 9.0);
    let l = (l as usize / 16 * 16).max(16);
    Some(if width >= height { (l, s) } else { (s, l) })
}

/// The source pixels one video pixel covers along one axis: the first one and their weights.
struct Taps {
    first: usize,
    weights: Vec<f32>,
}

/// Each output pixel averages the stretch `start + j * scale .. start + (j + 1) * scale` of the source,
/// weighting the source pixels at its ends by how much of them it covers.
fn taps(src_len: usize, start: f64, len: f64, out_len: usize) -> Vec<Taps> {
    let scale = len / out_len as f64;
    (0..out_len)
        .map(|j| {
            let a = start + j as f64 * scale;
            let b = a + scale;
            let first = (a.floor().max(0.0) as usize).min(src_len - 1);
            let end = (b.ceil() as usize).clamp(first + 1, src_len);
            let mut weights: Vec<f32> = (first..end)
                .map(|k| (b.min(k as f64 + 1.0) - a.max(k as f64)).max(0.0) as f32)
                .collect();
            let sum: f32 = weights.iter().sum();
            if sum > 0.0 {
                weights.iter_mut().for_each(|w| *w /= sum);
            } else {
                weights = vec![1.0];
            }
            Taps { first, weights }
        })
        .collect()
}

/// Makes video frames from a stack (or a photo): crops its middle to the video's shape and scales it
/// down by averaging the area each video pixel covers.
pub struct FrameMaker {
    src: (usize, usize),
    out: (usize, usize),
    cols: Vec<Taps>,
    rows: Vec<Taps>,
    /// The source columns the video uses.
    x_range: (usize, usize),
    /// From the photos' colours to sRGB, whose colours are those of BT.709.
    to_srgb: Option<ToSrgb>,
}

impl FrameMaker {
    /// For a stack of `src_w` x `src_h` and a video of `out_w` x `out_h` (both even).
    pub fn new(src_w: usize, src_h: usize, out_w: usize, out_h: usize) -> Result<FrameMaker, String> {
        if src_w == 0 || src_h == 0 || out_w < 2 || out_h < 2 || out_w % 2 != 0 || out_h % 2 != 0 {
            return Err(format!("cannot make a {out_w}x{out_h} video from {src_w}x{src_h} frames"));
        }
        let (sw, sh) = (src_w as f64, src_h as f64);
        let aspect = out_w as f64 / out_h as f64;
        let (cw, ch) = if sw / sh > aspect { (sh * aspect, sh) } else { (sw, sw / aspect) };
        let cols = taps(src_w, (sw - cw) / 2.0, cw, out_w);
        let rows = taps(src_h, (sh - ch) / 2.0, ch, out_h);
        let x_range = (cols[0].first, cols.last().map(|t| t.first + t.weights.len()).unwrap_or(src_w));
        Ok(FrameMaker { src: (src_w, src_h), out: (out_w, out_h), cols, rows, x_range, to_srgb: None })
    }

    /// For photos with this colour profile (ICC; `None` is sRGB).
    pub fn with_profile(mut self, profile: Option<&[u8]>) -> FrameMaker {
        self.to_srgb = profile.and_then(ToSrgb::new);
        self
    }

    pub fn size(&self) -> (usize, usize) {
        self.out
    }

    /// The stack so far (or a photo) as a video frame; `None` if it is empty or not the size this maker
    /// is for.
    pub fn frame(&self, stack: &impl Levels) -> Option<Yuv420> {
        if stack.levels_size() != Some(self.src) {
            return None;
        }
        let (w, h) = self.out;
        let (cw, ch) = (w / 2, h / 2);
        let (x0, x1) = self.x_range;
        let mut y = vec![0u8; w * h];
        let mut u = vec![0u8; cw * ch];
        let mut v = vec![0u8; cw * ch];
        y.par_chunks_mut(2 * w)
            .zip(u.par_chunks_mut(cw))
            .zip(v.par_chunks_mut(cw))
            .enumerate()
            .for_each_init(
                || (vec![0f32; (x1 - x0) * 3], [vec![0f32; w * 3], vec![0f32; w * 3]]),
                |(column_sums, rgb), (pair, ((y_rows, u_row), v_row))| {
                    for (r, out) in rgb.iter_mut().enumerate() {
                        // Down the columns first, over the source rows this video row covers...
                        let taps = &self.rows[pair * 2 + r];
                        column_sums.fill(0.0);
                        for (k, &weight) in taps.weights.iter().enumerate() {
                            stack.add_row_levels(taps.first + k, x0, x1, weight, column_sums);
                        }
                        // ...then across.
                        for (j, taps) in self.cols.iter().enumerate() {
                            let mut sum = [0f32; 3];
                            for (k, &weight) in taps.weights.iter().enumerate() {
                                let i = (taps.first - x0 + k) * 3;
                                for c in 0..3 {
                                    sum[c] += column_sums[i + c] * weight;
                                }
                            }
                            out[j * 3..j * 3 + 3].copy_from_slice(&sum);
                        }
                        if let Some(to_srgb) = &self.to_srgb {
                            to_srgb.apply(out);
                        }
                    }
                    to_yuv(rgb, w, y_rows, u_row, v_row);
                },
            );
        Some(Yuv420 { width: w, height: h, y, u, v })
    }
}

const KR: f32 = 0.2126;
const KB: f32 = 0.0722;
const KG: f32 = 1.0 - KR - KB;

fn byte(v: f32) -> u8 {
    (v + 0.5).clamp(0.0, 255.0) as u8
}

/// Two rows of RGB levels (0 to 255) to BT.709 limited-range YUV: two rows of Y and one of U and V.
fn to_yuv(rgb: &[Vec<f32>; 2], w: usize, y_rows: &mut [u8], u_row: &mut [u8], v_row: &mut [u8]) {
    let luma = |p: &[f32]| KR * p[0] + KG * p[1] + KB * p[2];
    for (r, row) in rgb.iter().enumerate() {
        for x in 0..w {
            y_rows[r * w + x] = byte(16.0 + luma(&row[x * 3..x * 3 + 3]) * (219.0 / 255.0));
        }
    }
    for cx in 0..w / 2 {
        let mut p = [0f32; 3];
        for row in rgb {
            for x in [cx * 2, cx * 2 + 1] {
                for c in 0..3 {
                    p[c] += row[x * 3 + c] * 0.25;
                }
            }
        }
        let l = luma(&p);
        u_row[cx] = byte(128.0 + (p[2] - l) / (2.0 * (1.0 - KB)) * (224.0 / 255.0));
        v_row[cx] = byte(128.0 + (p[0] - l) / (2.0 * (1.0 - KR)) * (224.0 / 255.0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stack::{Mode, Stacker};

    fn stack_of(mode: Mode, frames: &[Rgb<u8>]) -> Stacker {
        let mut s = Stacker::new(mode);
        frames.iter().for_each(|f| s.add(f).unwrap());
        s
    }

    /// A grey frame with some pixels set to `bright`.
    fn grey(width: usize, height: usize, bright: &[(usize, usize)], level: u8) -> Rgb<u8> {
        let mut data = vec![0u8; width * height * 3];
        for &(x, y) in bright {
            data[(y * width + x) * 3..(y * width + x) * 3 + 3].fill(level);
        }
        Rgb { width, height, data }
    }

    fn luma_of(level: f32) -> u8 {
        byte(16.0 + level * 219.0 / 255.0)
    }

    #[test]
    fn video_sizes() {
        assert_eq!(video_size(9504, 5346, 2160), Some((3840, 2160)));
        assert_eq!(video_size(9504, 5346, 1080), Some((1920, 1080)));
        // 3:2 keeps its shape, rounded to a multiple of 16.
        assert_eq!(video_size(6000, 4000, 2160), Some((3232, 2160)));
        assert_eq!(video_size(4000, 6000, 2160), Some((2160, 3232)));
        assert_eq!(video_size(4000, 3000, 1080), Some((1440, 1080)));
        // Wider than 16:9 is cropped to 16:9.
        assert_eq!(video_size(12000, 3000, 2160), Some((3840, 2160)));
        // Never enlarged.
        assert_eq!(video_size(1920, 1080, 2160), Some((1920, 1080)));
        assert_eq!(video_size(1001, 563, 2160), Some((992, 562)));
        assert_eq!(video_size(10, 10, 2160), None);
    }

    #[test]
    fn colours_are_bt709_limited_range() {
        let red = Rgb { width: 2, height: 2, data: [255, 0, 0].repeat(4) };
        let f = FrameMaker::new(2, 2, 2, 2).unwrap().frame(&stack_of(Mode::Lighten, &[red])).unwrap();
        assert_eq!((f.y[0], f.u[0], f.v[0]), (63, 102, 240));
        let white = Rgb { width: 2, height: 2, data: vec![255; 12] };
        let f = FrameMaker::new(2, 2, 2, 2).unwrap().frame(&stack_of(Mode::Lighten, &[white])).unwrap();
        assert_eq!((f.y[0], f.u[0], f.v[0]), (235, 128, 128));
    }

    #[test]
    fn other_colours_become_srgb() {
        let frame = |colour: [u8; 3], profile: Option<&[u8]>| {
            let photo = Rgb { width: 2, height: 2, data: colour.repeat(4) };
            let f = FrameMaker::new(2, 2, 2, 2).unwrap().with_profile(profile).frame(&photo).unwrap();
            (f.y[0], f.u[0], f.v[0])
        };
        let p3 = crate::profile::display_p3();
        // This P3 green is sRGB's (89, 203, 85): more vivid than the same numbers in sRGB.
        assert_eq!(frame([120, 200, 100], Some(&p3)), frame([89, 203, 85], None));
        assert_ne!(frame([120, 200, 100], Some(&p3)), frame([120, 200, 100], None));
        assert_eq!(frame([255; 3], Some(&p3)), (235, 128, 128));
        assert_eq!(frame([120, 200, 100], Some(b"not a profile")), frame([120, 200, 100], None));
    }

    #[test]
    fn scaling_averages_the_area_covered() {
        // 5x5 to 2x2: each video pixel covers 2.5 x 2.5 source pixels. A lone bright pixel in the
        // bottom-right corner is 1 / 6.25 of the bottom-right video pixel.
        let s = stack_of(Mode::Lighten, &[grey(5, 5, &[(4, 4)], 255)]);
        let f = FrameMaker::new(5, 5, 2, 2).unwrap().frame(&s).unwrap();
        assert_eq!(f.y, [16, 16, 16, luma_of(255.0 / 6.25)]);
        // A pixel on the boundary is shared: half its area in each of the two video pixels.
        let s = stack_of(Mode::Lighten, &[grey(5, 5, &[(2, 0), (2, 1)], 255)]);
        let f = FrameMaker::new(5, 5, 2, 2).unwrap().frame(&s).unwrap();
        let half = luma_of(255.0 * 2.0 * 0.5 / 6.25);
        assert_eq!(&f.y[..2], [half, half]);
    }

    #[test]
    fn a_different_shape_is_cropped_from_the_middle() {
        // 6x2 into 4x2: the outer columns are cropped away.
        let s = stack_of(Mode::Lighten, &[grey(6, 2, &[(0, 0), (5, 1)], 255)]);
        let f = FrameMaker::new(6, 2, 4, 2).unwrap().frame(&s).unwrap();
        assert!(f.y.iter().all(|&v| v == 16), "{:?}", f.y);
        let s = stack_of(Mode::Lighten, &[grey(6, 2, &[(1, 0)], 255)]);
        let f = FrameMaker::new(6, 2, 4, 2).unwrap().frame(&s).unwrap();
        assert_eq!(f.y[0], 235);
    }

    #[test]
    fn every_mode_gives_its_levels() {
        let a = grey(4, 2, &[(0, 0)], 200);
        let b = grey(4, 2, &[(0, 0)], 100);
        let maker = FrameMaker::new(4, 2, 4, 2).unwrap();
        assert_eq!(maker.frame(&stack_of(Mode::Lighten, &[a.clone(), b.clone()])).unwrap().y[0], luma_of(200.0));
        assert_eq!(maker.frame(&stack_of(Mode::Mean, &[a.clone(), b.clone()])).unwrap().y[0], luma_of(150.0));
        assert_eq!(maker.frame(&stack_of(Mode::Latest, &[a.clone(), b.clone()])).unwrap().y[0], luma_of(100.0));
        let comet = stack_of(Mode::Comet { length: 1.0 }, &[a, b]);
        // After one frame the 200 has faded to 2 % (4), so the 100 is brighter.
        assert_eq!(maker.frame(&comet).unwrap().y[0], luma_of(100.0));
    }

    #[test]
    fn a_stack_of_another_size_gives_no_frame() {
        let maker = FrameMaker::new(4, 2, 4, 2).unwrap();
        assert!(maker.frame(&Stacker::new(Mode::Lighten)).is_none());
        assert!(maker.frame(&stack_of(Mode::Lighten, &[grey(6, 2, &[], 0)])).is_none());
        assert!(FrameMaker::new(4, 2, 3, 2).is_err());
    }

    #[test]
    fn a_photo_makes_the_frame_of_a_plain_time_lapse() {
        let a = grey(6, 4, &[(1, 1), (4, 2)], 200);
        let b = grey(6, 4, &[(2, 1)], 90);
        let maker = FrameMaker::new(6, 4, 4, 2).unwrap();
        // The frame of a photo is the frame of a stack of that photo alone...
        assert_eq!(maker.frame(&a), maker.frame(&stack_of(Mode::Lighten, std::slice::from_ref(&a))));
        // ...and of the latest photo, whatever came before.
        assert_eq!(maker.frame(&b), maker.frame(&stack_of(Mode::Latest, &[a.clone(), b.clone()])));
        assert_ne!(maker.frame(&b), maker.frame(&stack_of(Mode::Lighten, &[a, b.clone()])));
        assert!(maker.frame(&grey(4, 4, &[], 0)).is_none());
    }
}
