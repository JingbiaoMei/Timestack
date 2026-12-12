//! Resampling a frame through an affine transform: the step that lines frames up on the stars.

use rayon::prelude::*;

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
}
