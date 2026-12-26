//! Draw the scene before sampling through the Bayer filters. Occlusion is in
//! camera coordinates, including when a star passes behind the sloping roof.

use super::*;
use super::tests::{Scratch, sky_turn};
use crate::develop::{Area, HotPixelSearch, Mosaic, demosaic};
use crate::stars::tests::{Rng, add_star};

const W: usize = 800;
const H: usize = 510;
const AREA: Area = Area { x: 0, y: 0, width: W, height: H };
const WB: [f32; 3] = [1.8, 1.0, 1.4];

fn sensor(data: &[u16]) -> Mosaic<'_> {
    Mosaic { data, width: W, height: H, pattern: [[0, 1], [1, 2]], black: [[512.0; 2]; 2], white: [[15360.0; 2]; 2], active: AREA }
}

fn ground(x: i32, y: i32, snow: bool) -> Option<([f64; 3], bool)> {
    let roof = 265 + (x - 598).abs() * 2 / 3;
    if (532..=664).contains(&x) && y >= roof && y <= 391 {
        return Some((if (577..610).contains(&x) && (313..345).contains(&y) && x != 593 && y != 328 {
            [0.30, 0.19, 0.07]
        } else if y < roof + 10 { [0.002; 3] } else { [0.011, 0.009, 0.006] }, false));
    }
    let ridge = 334.0 + 26.0 * (x as f64 / 68.0).sin() + 8.0 * (x as f64 / 17.0).cos();
    if y > 439 - (x * 37 % 13) {
        return Some(([0.0007; 3], false));
    }
    if snow && (ridge..ridge + 45.0).contains(&(y as f64)) {
        return Some(([0.055, 0.056, 0.058], false));
    }
    if y as f64 >= ridge {
        return Some(([0.003, 0.004 + (x as f64 / 9.0).sin() * 0.0005, 0.003], false));
    }
    let trunk = (x - 190).abs() <= (y - 142) / 32 + 1 && y >= 142;
    let branch = (0..7).any(|k| {
        let d = if k % 2 == 0 { x - 190 } else { 190 - x };
        let row = 188 + 23 * k - d * 2 / 3;
        (0..=45 + k * 6).contains(&d) && ((y - row).abs() <= (k + 2) / 4 ||
            (d >= 27 && d < 56 && y == row - (d - 27)))
    });
    (trunk || branch).then_some(([0.001; 3], branch && !trunk))
}

fn run(mm: usize, cloud: bool, moon: bool, n: usize, snow: bool) {
    let label = format!("{mm}mm-cloud{cloud}-moon{moon}-snow{snow}");
    let scratch = Scratch::new(&label);
    let mid = n / 2;
    let mut rng = Rng(333 + mm as u64);
    let field: Vec<_> = (0..310).map(|_| (rng.next() * 850.0 - 25.0, rng.next() * 400.0 - 20.0, 0.025 + rng.next().powi(3) * 0.42)).collect();
    let scene: Vec<_> = (0..W * H).map(|i| ground((i % W) as i32, (i / W) as i32, snow)).collect();
    let mut truth = Vec::new();
    let mut raws = Vec::new();
    for frame in 0..n {
        let time = frame as f64 - mid as f64;
        let t = sky_turn(0.35 * time, mm as f64 / 36.0 * W as f64, 400.0, 255.0);
        let mut light = Plane::new(W, H);
        for &(x, y, bright) in &field {
            let (x, y) = t.apply((x, y));
            if x > -6.0 && y > -6.0 && x < (W + 6) as f64 && y < (H + 6) as f64 {
                add_star(&mut light, x, y, bright, 1.35);
            }
        }
        let mut raw = Vec::new();
        for p in 0..W * H {
            let (x, y) = (p % W, p / W);
            let c = [[0, 1], [1, 2]][y % 2][x % 2];
            let flux = if let Some((colour, _)) = scene[p] {
                colour[c] * if moon { 2.8 } else { 1.0 }
            } else {
                let glow = 0.014 + 0.025 * (y as f64 / 360.0).powi(3);
                let haze = if cloud { 0.5 + 0.5 * (x as f64 / 67.0 + y as f64 / 23.0 + time * 0.14).sin() } else { 0.0 };
                let moonlight = if moon { 0.054 - 0.026 * (x as f64 / 800.0) } else { 0.0 };
                (glow + moonlight + 0.007 * haze) * [0.78, 1.0, 1.16][c] + light.data[p] as f64 * (1.0 - 0.35 * haze)
            };
            let signal = flux * 14848.0 / WB[c] as f64;
            if frame == mid { truth.push((512.0 + signal).round() as u16); }
            let satellite = frame == 1 && y == 70 + x / 8;
            let plane = frame == 3 && (y.abs_diff(270 - x / 4) <= 1 || (x % 53 < 4 && y.abs_diff(270 - x / 4) < 4));
            let hot = matches!((x, y), (35, 83) | (440, 470) | (327, 399));
            let noise = rng.normal() * (signal * 2.0 + 36.0).sqrt();
            let spike = if hot { 15000.0 } else if satellite || plane { 3200.0 } else { 0.0 };
            raw.push((512.0 + signal + noise + spike).round().clamp(0.0, 16383.0) as u16);
        }
        raws.push(raw);
    }
    let mut search = HotPixelSearch::default();
    for k in 0..5 { search.add(&sensor(&raws[k * (n - 1) / 4])).unwrap(); }
    let hot = search.finish();
    let mut single = Rgb::new(0, 0);
    let frames: Vec<_> = raws.iter().enumerate().map(|(i, raw)| {
        let image = demosaic(&sensor(raw), AREA, WB, &hot);
        if i == mid { single = image.clone(); }
        let dev = Developed { image, white_balance: WB, xyz_to_camera: None, orientation: 1, make: "Test".into(), model: "Bayer".into() };
        prepare_developed(dev, &scratch.0.join(format!("{i}")), &picture::settings(H)).unwrap()
    }).collect();
    let layers = integrate(&frames, |_, _| true).unwrap();
    assert_eq!(layers.warning, None, "{label}");
    assert_eq!(layers.aligned, n);
    let reference = demosaic(&sensor(&truth), AREA, WB, &HotPixels::default());
    let mut picture = layers.ground;
    let (mut wrong, mut far, mut branches, mut lost) = (0, 0, 0, 0);
    let mut bands = [[0.0; 2]; 2];
    let mut mask_image = Rgb::new(W, H);
    let mut errors = Vec::new();
    for (p, &mask) in layers.mask.data.iter().enumerate() {
        let (x, y) = (p % W, p / W);
        let sky = scene[p].is_none();
        if mask == 255 { picture.data[3 * p..][..3].copy_from_slice(&layers.sky.data[3 * p..][..3]); }
        let miss = (mask == 255) != sky;
        mask_image.data[3*p..][..3].copy_from_slice(&[if miss {255} else {0}, mask / 2, if sky {100} else {0}]);
        if scene[p].is_some_and(|s| s.1) { branches += 1; lost += miss as usize; }
        let near = |d: usize| (y.saturating_sub(d)..=(y + d).min(H - 1)).any(|r| {
            (x.saturating_sub(d)..=(x + d).min(W - 1)).any(|j| scene[r * W + j].is_none() != sky)
        });
        if miss {
            wrong += 1;
            if !near(3) {
                far += 1;
                if errors.len() < 12 { errors.push((x, y)); }
            }
        }
        if near(5) {
            for c in 0..3 {
                bands[sky as usize][0] += picture.data[3 * p + c] as f64 * WB[c] as f64;
                bands[sky as usize][1] += reference.data[3 * p + c] as f64 * WB[c] as f64;
            }
        }
    }
    let bias = bands.map(|[a, b]| a / b - 1.0);
    let width = |img| {
        let mut widths: Vec<_> = stars::detect(&stars::luminance(img, 2), &stars::Params { tile: 16, ..Default::default() }).into_iter()
            .filter(|s| s.y < 60.0).map(|s| s.fwhm * 2.0).collect();
        let mid = widths.len() / 2;
        *widths.select_nth_unstable_by(mid, f32::total_cmp).1
    };
    let (one, many) = (width(&single), width(&picture));
    let noise = |y0| {
        let spread = |img: &Rgb<u16>| {
            let mut sq = 0.0;
            let mut count = 0;
            for y in y0..y0 + 30 {
                for x in 30..750 {
                    if field.iter().any(|&(u, v, _)| (u - x as f64).abs() < 7.0 && (v - y as f64).abs() < 7.0) { continue; }
                    let i = (y * W + x) * 3 + 1;
                    sq += (img.data[i] as f64 - reference.data[i] as f64).powi(2);
                    count += 1;
                }
            }
            (sq / count as f64).sqrt()
        };
        spread(&picture) / spread(&single)
    };
    let (sky_noise, ground_noise) = (noise(24), noise(390));
    eprintln!("{label} n={n}: wrong {wrong}/{} far {far} {errors:?} branches lost {lost}/{branches} bias {bias:?} FWHM {one:.3}->{many:.3} noise sky {sky_noise:.3} ground {ground_noise:.3}", W * H);
    if let Some(dir) = std::env::var_os("NIGHTSCAPE_DRAWINGS") {
        crate::output::write_jpeg(&mask_image, &Path::new(&dir).join(format!("{label}-errors.jpg")), 98, None).unwrap();
        let display = crate::color::to_srgb16(&picture, &crate::color::Look::camera(WB, None, 2.0));
        let image = Rgb { width: W, height: H, data: display.data.iter().map(|v| (v >> 8) as u8).collect() };
        crate::output::write_jpeg(&image, &Path::new(&dir).join(format!("{label}.jpg")), 98, None).unwrap();
    }
    assert!(wrong * 100 < W * H && far == 0);
    assert!(lost * 10 < branches);
    assert!(bias.iter().all(|e| e.abs() < 0.02));
    assert!(many <= one * 1.05);
    assert!(sky_noise < 1.3 / (n as f64).sqrt() && ground_noise < 1.1 / (n as f64).sqrt());
}

#[test]
fn wide_haze() { run(14, true, false, 12, false); }
#[test]
fn wide_moon() { run(14, false, true, 16, false); }
#[test]
fn normal_haze() { run(35, true, false, 12, false); }
#[test]
fn normal_moon() { run(35, false, true, 16, false); }

#[test]
fn a_bump_or_unrelated_points_leave_a_ground_picture() {
    let scratch = Scratch::new("bump");
    let mut rng = Rng(118);
    for moved in [true, false] {
        let frames: Vec<_> = (0..5).map(|i| {
            let mut image = Rgb::new(320, 220);
            for (p, rgb) in image.data.chunks_exact_mut(3).enumerate() {
                let (x, y) = (p % 320, p / 320);
                let shift = if moved && i == 0 { 4 } else { 0 };
                rgb.fill(if y < 160 { 1500 } else if (x + shift) % 18 < 8 { 450 } else { 100 });
            }
            let dev = Developed { image, white_balance: [1.0; 3], xyz_to_camera: None, orientation: 1, make: String::new(), model: String::new() };
            let mut frame = prepare_developed(dev, &scratch.0.join(format!("{i}")), &picture::settings(220)).unwrap();
            // The same number of peaks, but none belong to the same star field.
            frame.stars = (0..25).map(|_| Star {
                x: rng.next() * 320.0, y: rng.next() * 140.0, peak: 100.0,
                flux: 300.0, fwhm: 3.0, elongation: 1.0,
            }).collect();
            frame
        }).collect();
        let layers = integrate(&frames, |_, _| true).unwrap();
        assert_eq!(layers.warning, Some(if moved { "moved" } else { "clouds" }));
        assert_eq!(layers.ground.data[0], 1500);
        assert!(layers.mask.data.iter().all(|&m| m == 0));
    }
}

#[test]
fn snow_wide_haze() { run(14, true, false, 12, true); }
#[test]
fn snow_wide_moon() { run(14, false, true, 16, true); }
#[test]
fn snow_normal_haze() { run(35, true, false, 12, true); }
#[test]
fn snow_normal_moon() { run(35, false, true, 16, true); }
