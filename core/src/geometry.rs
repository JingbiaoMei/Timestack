//! Plane transforms for star alignment, and their least-squares fits to matched points.
//!
//! A camera turning on a tripod under a fixed sky sees each frame as a projective transform
//! (homography) of the others, if the lens has no distortion. A similarity (turn, scale, shift) is
//! the cheap first guess that RANSAC works with.

/// A point in pixel coordinates: (0, 0) is the centre of the top-left pixel.
pub type Point = (f64, f64);

/// A projective transform: (x, y) goes to ((h0 x + h1 y + h2) / w, (h3 x + h4 y + h5) / w), where
/// w = h6 x + h7 y + h8.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Homography {
    pub h: [f64; 9],
}

impl Homography {
    pub fn identity() -> Self {
        Self { h: [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0] }
    }

    /// Scale and turn about the origin by `angle` radians, then shift by (dx, dy).
    pub fn similarity(scale: f64, angle: f64, dx: f64, dy: f64) -> Self {
        let (s, c) = angle.sin_cos();
        Self { h: [scale * c, -scale * s, dx, scale * s, scale * c, dy, 0.0, 0.0, 1.0] }
    }

    pub fn apply(&self, (x, y): Point) -> Point {
        let h = &self.h;
        let w = h[6] * x + h[7] * y + h[8];
        ((h[0] * x + h[1] * y + h[2]) / w, (h[3] * x + h[4] * y + h[5]) / w)
    }

    /// `self` after `first`: the point goes through `first`, then through `self`.
    pub fn after(&self, first: &Homography) -> Homography {
        let (a, b) = (&self.h, &first.h);
        let mut h = [0.0; 9];
        for r in 0..3 {
            for c in 0..3 {
                h[r * 3 + c] = (0..3).map(|k| a[r * 3 + k] * b[k * 3 + c]).sum();
            }
        }
        Homography { h }.normalized()
    }

    pub fn inverse(&self) -> Option<Homography> {
        let h = &self.h;
        let cof = [
            h[4] * h[8] - h[5] * h[7],
            h[2] * h[7] - h[1] * h[8],
            h[1] * h[5] - h[2] * h[4],
            h[5] * h[6] - h[3] * h[8],
            h[0] * h[8] - h[2] * h[6],
            h[2] * h[3] - h[0] * h[5],
            h[3] * h[7] - h[4] * h[6],
            h[1] * h[6] - h[0] * h[7],
            h[0] * h[4] - h[1] * h[3],
        ];
        let det = h[0] * cof[0] + h[1] * cof[3] + h[2] * cof[6];
        (det.abs() > 1e-12).then(|| Homography { h: cof.map(|v| v / det) }.normalized())
    }

    /// The same transform with h8 = 1 (when it is not zero).
    fn normalized(self) -> Homography {
        let s = self.h[8];
        if s.abs() > 1e-12 { Homography { h: self.h.map(|v| v / s) } } else { self }
    }

    /// Scale and turn of the linear part at the origin (exact for a similarity).
    pub fn scale_and_angle(&self) -> (f64, f64) {
        let h = &self.h;
        let scale = ((h[0] * h[4] - h[1] * h[3]) / (h[8] * h[8])).abs().sqrt();
        (scale, h[3].atan2(h[0]))
    }
}

fn centroid(points: &[Point]) -> Point {
    let n = points.len() as f64;
    let (sx, sy) = points.iter().fold((0.0, 0.0), |(sx, sy), &(x, y)| (sx + x, sy + y));
    (sx / n, sy / n)
}

/// The similarity that maps `from` onto `to` with the least squared error. Needs two or more
/// distinct points.
pub fn fit_similarity(from: &[Point], to: &[Point]) -> Option<Homography> {
    assert_eq!(from.len(), to.len());
    if from.len() < 2 {
        return None;
    }
    let (fx, fy) = centroid(from);
    let (tx, ty) = centroid(to);
    let (mut a, mut b, mut norm) = (0.0, 0.0, 0.0);
    for (&(x, y), &(u, v)) in from.iter().zip(to) {
        let (x, y, u, v) = (x - fx, y - fy, u - tx, v - ty);
        a += u * x + v * y;
        b += v * x - u * y;
        norm += x * x + y * y;
    }
    if norm < 1e-12 {
        return None;
    }
    let (a, b) = (a / norm, b / norm);
    // [a -b; b a] (p - from centroid) + to centroid
    let h = [a, -b, tx - a * fx + b * fy, b, a, ty - b * fx - a * fy, 0.0, 0.0, 1.0];
    Some(Homography { h })
}

/// Moves the centroid to the origin and scales the mean distance from it to sqrt(2), which keeps
/// the homography fit well conditioned (Hartley's normalisation).
fn normalising(points: &[Point]) -> Option<Homography> {
    let (cx, cy) = centroid(points);
    let mean = points.iter().map(|&(x, y)| ((x - cx).powi(2) + (y - cy).powi(2)).sqrt()).sum::<f64>() / points.len() as f64;
    (mean > 1e-9).then(|| {
        let s = std::f64::consts::SQRT_2 / mean;
        Homography { h: [s, 0.0, -s * cx, 0.0, s, -s * cy, 0.0, 0.0, 1.0] }
    })
}

/// The homography that maps `from` onto `to`, by least squares on the linearised equations (the
/// normalised direct linear transform). Needs four or more points, no three of them in a line.
pub fn fit_homography(from: &[Point], to: &[Point]) -> Option<Homography> {
    assert_eq!(from.len(), to.len());
    if from.len() < 4 {
        return None;
    }
    let (nf, nt) = (normalising(from)?, normalising(to)?);
    let mut ata = [[0.0f64; 8]; 8];
    let mut atb = [0.0f64; 8];
    for (&p, &q) in from.iter().zip(to) {
        let (x, y) = nf.apply(p);
        let (u, v) = nt.apply(q);
        for (row, rhs) in [([x, y, 1.0, 0.0, 0.0, 0.0, -u * x, -u * y], u), ([0.0, 0.0, 0.0, x, y, 1.0, -v * x, -v * y], v)] {
            for i in 0..8 {
                atb[i] += row[i] * rhs;
                for j in 0..8 {
                    ata[i][j] += row[i] * row[j];
                }
            }
        }
    }
    let s = solve(ata, atb)?;
    let normalised = Homography { h: [s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7], 1.0] };
    Some(nt.inverse()?.after(&normalised.after(&nf)))
}

/// Solves `a x = b` by Gaussian elimination with partial pivoting.
fn solve<const N: usize>(mut a: [[f64; N]; N], mut b: [f64; N]) -> Option<[f64; N]> {
    for col in 0..N {
        let pivot = (col..N).max_by(|&i, &j| a[i][col].abs().total_cmp(&a[j][col].abs()))?;
        if a[pivot][col].abs() < 1e-12 {
            return None;
        }
        a.swap(col, pivot);
        b.swap(col, pivot);
        for row in col + 1..N {
            let f = a[row][col] / a[col][col];
            for k in col..N {
                a[row][k] -= f * a[col][k];
            }
            b[row] -= f * b[col];
        }
    }
    let mut x = [0.0; N];
    for row in (0..N).rev() {
        let s: f64 = (row + 1..N).map(|k| a[row][k] * x[k]).sum();
        x[row] = (b[row] - s) / a[row][row];
    }
    Some(x)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: Point, b: Point, tol: f64) -> bool {
        (a.0 - b.0).abs() <= tol && (a.1 - b.1).abs() <= tol
    }

    fn grid() -> Vec<Point> {
        (0..5).flat_map(|i| (0..4).map(move |j| (100.0 + 1700.0 * i as f64, 50.0 + 900.0 * j as f64))).collect()
    }

    /// A camera turning by about a degree: rotation, shift and a little perspective.
    fn sky_turn() -> Homography {
        Homography { h: [0.99985, -0.0174, 35.2, 0.0175, 0.99982, -61.7, 2.1e-7, -1.3e-7, 1.0] }
    }

    #[test]
    fn similarity_is_recovered_exactly() {
        let t = Homography::similarity(1.002, 0.013, -12.5, 40.25);
        let from = grid();
        let to: Vec<Point> = from.iter().map(|&p| t.apply(p)).collect();
        let fit = fit_similarity(&from, &to).unwrap();
        for (p, q) in from.iter().zip(&to) {
            assert!(close(fit.apply(*p), *q, 1e-9));
        }
        let (scale, angle) = fit.scale_and_angle();
        assert!((scale - 1.002).abs() < 1e-12 && (angle - 0.013).abs() < 1e-12);
    }

    #[test]
    fn homography_is_recovered_exactly() {
        let t = sky_turn();
        let from = grid();
        let to: Vec<Point> = from.iter().map(|&p| t.apply(p)).collect();
        let fit = fit_homography(&from, &to).unwrap();
        for (a, b) in fit.h.iter().zip(&t.h) {
            assert!((a - b).abs() < 1e-9 * b.abs().max(1.0), "{:?} vs {:?}", fit.h, t.h);
        }
    }

    #[test]
    fn homography_needs_four_points_off_a_line() {
        let line: Vec<Point> = (0..6).map(|i| (i as f64, 2.0 * i as f64)).collect();
        assert!(fit_homography(&line, &line).is_none());
        assert!(fit_homography(&line[..3], &line[..3]).is_none());
        assert!(fit_similarity(&[(1.0, 1.0)], &[(2.0, 2.0)]).is_none());
    }

    #[test]
    fn inverse_and_composition_undo_each_other() {
        let t = sky_turn();
        let inv = t.inverse().unwrap();
        for p in grid() {
            assert!(close(inv.apply(t.apply(p)), p, 1e-9));
            assert!(close(t.after(&inv).apply(p), p, 1e-9));
        }
        let shift = Homography::similarity(1.0, 0.0, 3.0, -4.0);
        assert!(close(shift.after(&t).apply((10.0, 20.0)), shift.apply(t.apply((10.0, 20.0))), 1e-9));
    }
}
