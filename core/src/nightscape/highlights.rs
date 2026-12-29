//! After a sensor clips in all three channels, multiplying by white
//! balance and the camera matrix gives white a false colour.

use super::*;
use crate::color::{Look, to_srgb16};

pub(super) fn reference(raw: &Rgb<u16>) -> Vec<u8> {
    raw.data.par_chunks_exact(3).map(|p| (p[0].min(p[1]).min(p[2]) >> 8) as u8).collect()
}

fn ramp(v: f32) -> f32 {
    let t = v.clamp(0., 1.);
    t * t * (3.0 - 2.0 * t)
}

pub(super) fn render(img: &Rgb<u16>, look: &Look, reference: &[u8], ground: bool) -> Rgb<u16> {
    let mut out = to_srgb16(img, look);
    if reference.is_empty() { return out; }
    if ground { suppress_mesh(&mut out); }
    // A flickering light can clip in the reference but fall well below
    // white in the mean. Require a bright result too, so that a rejected
    // trail in the reference cannot burn a line across a dark stack.
    out.data.par_chunks_mut(3 * 4096).zip(img.data.par_chunks(3 * 4096))
        .zip(reference.par_chunks(4096)).for_each(|((dst, raw), levels)| {
            for ((p, s), &level) in dst.chunks_exact_mut(3).zip(raw.chunks_exact(3)).zip(levels) {
                let clear = s[0].min(s[1]).min(s[2]);
                if clear < 42500 && level < 206 { continue; }
                let bright = p[0].min(p[1]).min(p[2]);
                let clipped = ramp((clear as f32 - 42500.0) / 21400.0);
                let reference = ramp((level as f32 - 206.0) / 43.0);
                let neutral = clipped.max(reference);
                let white = clipped.max(reference * ramp((bright as f32 - 28500.0) / 15500.0));
                // No hue survives clipping. Keep the stack's luminance if
                // the bright transient itself has been rejected.
                let grey = (p[0] as f32 + 2.0 * p[1] as f32 + p[2] as f32) * 0.25;
                for v in p {
                    *v = (*v as f32 * (1.0 - neutral) + grey * (neutral - white) + 65535.0 * white + 0.5) as u16;
                }
            }
        });
    out
}

/// The alternating 2 by 2 component of the Bayer interpolation gets very
/// visible beside clipped edges. A second difference along both axes is
/// zero on a straight horizontal or vertical step. Leave faint detail alone.
fn suppress_mesh(img: &mut Rgb<u16>) {
    let stride = img.width * 3;
    let mut above = img.row(0).to_vec();
    let mut row = vec![0; stride];
    for y in 1..img.height - 1 {
        let (done, rest) = img.data.split_at_mut((y + 1) * stride);
        let dst = &mut done[y * stride..];
        row.copy_from_slice(dst);
        for i in (3..stride - 3).step_by(3) {
            let peak = row[i].max(row[i + 1]).max(row[i + 2]);
            if peak <= 32000 { continue; }
            let weight = ramp((peak as f32 - 32000.0) / 21000.0);
            for j in i..i + 3 {
                let diff = |a: &[u16]| a[j - 3] as i32 - 2 * a[j] as i32 + a[j + 3] as i32;
                let checker = diff(&above) - 2 * diff(&row) + diff(rest);
                dst[j] = (row[j] as f32 - weight * checker as f32 / 16.0 + 0.5) as u16;
            }
        }
        std::mem::swap(&mut above, &mut row);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clipped_lamp_and_star_centres_are_white_but_a_coloured_star_stays_coloured() {
        let look = Look::camera([1.7, 1.0, 2.2], None, 0.8);
        let mut img = Rgb::new(40, 40);
        for (i, p) in img.data.chunks_exact_mut(3).enumerate() {
            if i % 40 < 10 || i == 820 { p.fill(65535); }
            if i == 821 { p.copy_from_slice(&[38000, 30000, 7800]); }
        }
        let levels = reference(&img);
        let plain = to_srgb16(&img, &look);
        for ground in [true, false] {
            let out = render(&img, &look, &levels, ground);
            for (p, &level) in out.data.chunks_exact(3).zip(&levels) {
                if level == 255 { assert_eq!(p, [65535; 3]); }
            }
            if !ground { assert_eq!(&out.data[2463..2466], &plain.data[2463..2466]); }
        }
        assert_eq!(render(&img, &look, &[], true), plain);
        img.data[2460..2463].copy_from_slice(&[800, 700, 600]);
        let out = render(&img, &look, &levels, false);
        let dim = &out.data[2460..2463];
        assert!(dim[0] < 20000 && dim == [dim[0]; 3]);
    }

    #[test]
    fn suppress_a_bright_checker_but_keep_the_step() {
        let mut img = Rgb::new(64, 64);
        for (i, p) in img.data.chunks_exact_mut(3).enumerate() {
            let base = if i % 64 < 32 { 55500 } else { 61000 };
            p.fill(if (i + i / 64) % 2 == 0 { base - 1000 } else { base + 1000 });
        }
        suppress_mesh(&mut img);
        for y in 1..63 {
            for x in 1..63 { assert_eq!(img.row(y)[3 * x], if x < 32 { 55500 } else { 61000 }); }
        }
    }
}
