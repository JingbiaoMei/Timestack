//! Resampling a frame through a transform: the step that lines frames up, on the stars or on the ground.

use rayon::prelude::*;

use crate::geometry::Homography;
use crate::image::Rgb;

/// Maps an output pixel (x, y) to the source position
/// (`m[0]*x + m[1]*y + m[2]`, `m[3]*x + m[4]*y + m[5]`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Affine {
    pub m: [f32; 6],
}

impl Affine {
    pub fn identity() -> Self {
        Self { m: [1.0, 0.0, 0.0, 0.0, 1.0, 0.0] }
    }

    pub fn translation(dx: f32, dy: f32) -> Self {
        Self { m: [1.0, 0.0, dx, 0.0, 1.0, dy] }
    }

    /// Scale and rotate about the origin, then shift: a similarity transform, as star alignment gives.
    pub fn similarity(scale: f32, angle_rad: f32, dx: f32, dy: f32) -> Self {
        let (s, c) = angle_rad.sin_cos();
        Self { m: [scale * c, -scale * s, dx, scale * s, scale * c, dy] }
    }
}

/// Bilinear resampling of `src` into `out` (any size). Positions outside the source become black.
pub fn warp_bilinear(src: &Rgb<u16>, t: &Affine, out: &mut Rgb<u16>) {
    let (sw, sh) = (src.width, src.height);
    if sw == 0 || sh == 0 {
        out.data.fill(0);
        return;
    }
    let (max_x, max_y) = ((sw - 1) as f32, (sh - 1) as f32);
    let ow = out.width;
    let m = t.m;
    let s = &src.data;
    out.data.par_chunks_mut(ow * 3).enumerate().for_each(|(y, row)| {
        let yf = y as f32;
        let (bx, by) = (m[1] * yf + m[2], m[4] * yf + m[5]);
        for (x, px) in row.chunks_exact_mut(3).enumerate() {
            let xf = x as f32;
            let sx = m[0] * xf + bx;
            let sy = m[3] * xf + by;
            if !(sx >= 0.0 && sy >= 0.0 && sx <= max_x && sy <= max_y) {
                px.fill(0);
                continue;
            }
            let (x0, y0) = (sx as usize, sy as usize);
            let (fx, fy) = (sx - x0 as f32, sy - y0 as f32);
            let x1 = (x0 + 1).min(sw - 1);
            let y1 = (y0 + 1).min(sh - 1);
            let (i00, i01) = ((y0 * sw + x0) * 3, (y0 * sw + x1) * 3);
            let (i10, i11) = ((y1 * sw + x0) * 3, (y1 * sw + x1) * 3);
            for c in 0..3 {
                let top = s[i00 + c] as f32 * (1.0 - fx) + s[i01 + c] as f32 * fx;
                let bottom = s[i10 + c] as f32 * (1.0 - fx) + s[i11 + c] as f32 * fx;
                px[c] = (top * (1.0 - fy) + bottom * fy + 0.5) as u16;
            }
        }
    });
}

/// Weights of the four samples around a position `f` (0 to 1) past the second (Catmull and Rom's cubic).
pub(crate) fn cubic(f: f32) -> [f32; 4] {
    let (f2, f3) = (f * f, f * f * f);
    [(-f3 + 2.0 * f2 - f) / 2.0, (3.0 * f3 - 5.0 * f2 + 2.0) / 2.0, (-3.0 * f3 + 4.0 * f2 + f) / 2.0, (f3 - f2) / 2.0]
}

/// Cubic resampling of `src` into `out` (any size): the output pixel p shows the source at `t(p)`. It keeps
/// fine detail that [`warp_bilinear`] softens. Positions outside the source show its nearest pixel;
/// returns which output pixels are inside.
pub fn warp_cubic(src: &Rgb<u8>, t: &Homography, out: &mut Rgb<u8>) -> Vec<bool> {
    cubic_rgb(src, t, out, |v| v.clamp(0.0, 255.0) as u8)
}

/// The same interpolation for camera RGB. Clip only after adding all sixteen taps.
pub(crate) fn cubic_rgb<T: Copy + Into<f32> + Default + Send + Sync>(
    src: &Rgb<T>, t: &Homography, out: &mut Rgb<T>, sample: impl Fn(f32) -> T + Sync,
) -> Vec<bool> {
    let (sw, sh, ow) = (src.width, src.height, out.width);
    let mut inside = vec![false; ow * out.height];
    if inside.is_empty() || sw == 0 || sh == 0 {
        out.data.fill(T::default());
        return inside;
    }
    let (max_x, max_y) = ((sw - 1) as f64, (sh - 1) as f64);
    out.data.par_chunks_mut(ow * 3).zip(inside.par_chunks_mut(ow)).enumerate().for_each(|(y, (row, inside))| {
        for (x, (px, inside)) in row.chunks_exact_mut(3).zip(inside).enumerate() {
            let (sx, sy) = t.apply((x as f64, y as f64));
            // A hair outside is rounding, not the edge.
            *inside = sx >= -1e-6 && sy >= -1e-6 && sx <= max_x + 1e-6 && sy <= max_y + 1e-6;
            let (sx, sy) = (sx.clamp(0.0, max_x), sy.clamp(0.0, max_y));
            let (x0, y0) = (sx as usize, sy as usize);
            let (wx, wy) = (cubic((sx - x0 as f64) as f32), cubic((sy - y0 as f64) as f32));
            let xs = [x0.saturating_sub(1), x0, (x0 + 1).min(sw - 1), (x0 + 2).min(sw - 1)];
            let ys = [y0.saturating_sub(1), y0, (y0 + 1).min(sh - 1), (y0 + 2).min(sh - 1)];
            let mut sum = [0.0f32; 3];
            for (&yy, &wy) in ys.iter().zip(&wy) {
                for (&xx, &wx) in xs.iter().zip(&wx) {
                    let s = &src.data[(yy * sw + xx) * 3..][..3];
                    for c in 0..3 {
                        sum[c] += s[c].into() * wx * wy;
                    }
                }
            }
            for c in 0..3 {
                px[c] = sample(sum[c] + 0.5);
            }
        }
    });
    inside
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pattern(w: usize, h: usize) -> Rgb<u16> {
        let mut img = Rgb::new(w, h);
        for (i, v) in img.data.iter_mut().enumerate() {
            *v = ((i * 7919) % 60000) as u16;
        }
        img
    }

    #[test]
    fn identity_copies_exactly() {
        let src = pattern(13, 9);
        let mut out = Rgb::new(13, 9);
        warp_bilinear(&src, &Affine::identity(), &mut out);
        assert_eq!(out, src);
    }

    #[test]
    fn whole_pixel_shift_moves_pixels() {
        let src = pattern(13, 9);
        let mut out = Rgb::new(13, 9);
        warp_bilinear(&src, &Affine::translation(2.0, 1.0), &mut out);
        for y in 0..9 {
            for x in 0..13 {
                let o = &out.data[(y * 13 + x) * 3..][..3];
                if x + 2 < 13 && y + 1 < 9 {
                    assert_eq!(o, &src.data[((y + 1) * 13 + x + 2) * 3..][..3]);
                } else {
                    assert_eq!(o, &[0, 0, 0], "outside the source at {x},{y}");
                }
            }
        }
    }

    #[test]
    fn half_pixel_shift_averages_neighbours() {
        let mut src = Rgb::new(2, 1);
        src.data.copy_from_slice(&[100, 200, 300, 300, 400, 501]);
        let mut out = Rgb::new(1, 1);
        warp_bilinear(&src, &Affine::translation(0.5, 0.0), &mut out);
        assert_eq!(out.data, [200, 300, 401]);
    }

    #[test]
    fn rotation_by_quarter_turn() {
        // Output (x, y) reads source (y, -x + 2) on a 3x3 image: a 90 degree rotation.
        let src = pattern(3, 3);
        let mut out = Rgb::new(3, 3);
        let t = Affine { m: [0.0, 1.0, 0.0, -1.0, 0.0, 2.0] };
        warp_bilinear(&src, &t, &mut out);
        for y in 0..3 {
            for x in 0..3 {
                let (sx, sy) = (y, 2 - x);
                assert_eq!(&out.data[(y * 3 + x) * 3..][..3], &src.data[(sy * 3 + sx) * 3..][..3]);
            }
        }
    }

    fn pattern8(w: usize, h: usize) -> Rgb<u8> {
        Rgb { width: w, height: h, data: (0..w * h * 3).map(|i| (i * 7919 % 251) as u8).collect() }
    }

    #[test]
    fn cubic_copies_exactly_on_whole_pixels() {
        let src = pattern8(13, 9);
        let mut out = Rgb::new(13, 9);
        assert!(warp_cubic(&src, &Homography::identity(), &mut out).iter().all(|&i| i));
        assert_eq!(out, src);
        let inside = warp_cubic(&src, &Homography::similarity(1.0, 0.0, 2.0, -1.0), &mut out);
        for y in 0..9 {
            for x in 0..13 {
                let o = &out.data[(y * 13 + x) * 3..][..3];
                assert_eq!(inside[y * 13 + x], x + 2 < 13 && y >= 1, "at {x},{y}");
                let nearest = (y.max(1) - 1) * 13 + (x + 2).min(12);
                assert_eq!(o, &src.data[nearest * 3..][..3], "at {x},{y}");
            }
        }
    }

    #[test]
    fn cubic_follows_a_slope_between_pixels() {
        let mut src = Rgb::new(10, 6);
        for (i, p) in src.data.chunks_exact_mut(3).enumerate() {
            p.fill((20 * (i % 10) + 8 * (i / 10)) as u8);
        }
        let mut out = Rgb::new(6, 2);
        warp_cubic(&src, &Homography::similarity(1.0, 0.0, 2.25, 1.5), &mut out);
        for (i, p) in out.data.chunks_exact(3).enumerate() {
            assert_eq!(p[0] as usize, 20 * (i % 6) + 8 * (i / 6) + 45 + 12);
        }
    }
}
