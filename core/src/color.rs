//! Turning linear camera RGB into sRGB for a finished picture.

use rayon::prelude::*;

use crate::image::Rgb;

pub(crate) type Matrix = [[f32; 3]; 3];

const IDENTITY: Matrix = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

/// Linear sRGB (D65) to CIE XYZ.
const SRGB_TO_XYZ: Matrix = [[0.4124564, 0.3575761, 0.1804375], [0.2126729, 0.7151522, 0.0721750], [0.0193339, 0.1191920, 0.9503041]];

pub(crate) fn mul(a: &Matrix, b: &Matrix) -> Matrix {
    let mut out = [[0.0; 3]; 3];
    for r in 0..3 {
        for c in 0..3 {
            out[r][c] = (0..3).map(|k| a[r][k] * b[k][c]).sum();
        }
    }
    out
}

pub(crate) fn invert(m: &Matrix) -> Option<Matrix> {
    let det = m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1]) - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
        + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0]);
    if det.abs() < 1e-9 {
        return None;
    }
    let mut out = [[0.0; 3]; 3];
    for r in 0..3 {
        for c in 0..3 {
            // Cofactor of (c, r), for the transpose.
            let (r1, r2) = ([1, 0, 0][c], [2, 2, 1][c]);
            let (c1, c2) = ([1, 0, 0][r], [2, 2, 1][r]);
            let minor = m[r1][c1] * m[r2][c2] - m[r1][c2] * m[r2][c1];
            out[r][c] = if (r + c) % 2 == 0 { minor } else { -minor } / det;
        }
    }
    Some(out)
}

/// The matrix from white-balanced camera RGB to linear sRGB, made as dcraw makes it: the camera
/// RGB of each sRGB primary, each row scaled so that white stays white, then inverted.
pub fn camera_to_srgb(xyz_to_camera: &Matrix) -> Option<Matrix> {
    let mut camera_from_srgb = mul(xyz_to_camera, &SRGB_TO_XYZ);
    for row in &mut camera_from_srgb {
        let sum: f32 = row.iter().sum();
        if sum.abs() < 1e-6 {
            return None;
        }
        row.iter_mut().for_each(|v| *v /= sum);
    }
    invert(&camera_from_srgb)
}

/// How linear camera RGB becomes a picture.
#[derive(Clone, Debug)]
pub struct Look {
    /// Multipliers for camera R, G and B.
    pub white_balance: [f32; 3],
    /// From white-balanced camera RGB to linear sRGB.
    pub matrix: Matrix,
    /// Brightness multiplier, before the sRGB curve.
    pub gain: f32,
}

impl Look {
    /// The camera's own white balance and colours, when its colour matrix is known; otherwise
    /// camera RGB is treated as sRGB.
    pub fn camera(white_balance: [f32; 3], xyz_to_camera: Option<&Matrix>, gain: f32) -> Look {
        Look { white_balance, matrix: xyz_to_camera.and_then(camera_to_srgb).unwrap_or(IDENTITY), gain }
    }
}

pub(crate) fn srgb_curve(v: f32) -> f32 {
    if v <= 0.003_130_8 { 12.92 * v } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }
}

/// Linear camera RGB (0 to 65535) to 16-bit sRGB with the sRGB curve.
pub fn to_srgb16(img: &Rgb<u16>, look: &Look) -> Rgb<u16> {
    let curve: Vec<u16> = (0..=65535u32).map(|i| (srgb_curve(i as f32 / 65535.0) * 65535.0 + 0.5) as u16).collect();
    let mut m = look.matrix;
    for row in &mut m {
        for (c, v) in row.iter_mut().enumerate() {
            *v *= look.white_balance[c] * look.gain;
        }
    }
    let mut out = Rgb::new(img.width, img.height);
    out.data.par_chunks_mut(3 * 4096).zip(img.data.par_chunks(3 * 4096)).for_each(|(o, i)| {
        for (op, ip) in o.chunks_exact_mut(3).zip(i.chunks_exact(3)) {
            let cam = [ip[0] as f32, ip[1] as f32, ip[2] as f32];
            for r in 0..3 {
                let v = m[r][0] * cam[0] + m[r][1] * cam[1] + m[r][2] * cam[2];
                op[r] = curve[v.clamp(0.0, 65535.0) as usize];
            }
        }
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inverse_undoes_the_matrix() {
        let m = [[0.7, 0.2, 0.1], [-0.3, 1.2, 0.1], [0.05, -0.4, 1.3]];
        let i = invert(&m).unwrap();
        let p = mul(&m, &i);
        for r in 0..3 {
            for c in 0..3 {
                assert!((p[r][c] - IDENTITY[r][c]).abs() < 1e-5, "{p:?}");
            }
        }
    }

    #[test]
    fn white_stays_white() {
        // The Sony A7R IV's matrix (D65), as published in dcraw / Adobe DNG Converter.
        let xyz_to_camera = [[0.7662, -0.3686, -0.0473], [-0.4459, 1.2263, 0.2423], [-0.0647, 0.1491, 0.6340]];
        let m = camera_to_srgb(&xyz_to_camera).unwrap();
        for row in m {
            assert!((row.iter().sum::<f32>() - 1.0).abs() < 1e-4, "{m:?}");
        }
        let grey = Rgb { width: 1, height: 1, data: vec![8000, 16000, 10000] };
        let look = Look::camera([2.0, 1.0, 1.6], Some(&xyz_to_camera), 1.0);
        let out = to_srgb16(&grey, &look);
        assert!(out.data.iter().all(|&v| v.abs_diff(out.data[0]) <= 2), "{:?}", out.data);
        // 16000 of 65535 is 24.4% linear: sRGB 0.531.
        assert!((out.data[1] as f32 / 65535.0 - 0.5313).abs() < 0.001, "{:?}", out.data);
    }
}
