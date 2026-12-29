//! Draw independent views through the same sensor. Choose a consecutive range
//! with NIGHTSCAPE_FIRST and NIGHTSCAPE_COUNT. Each block of twelve contains
//! every foreground, with geometry, optics and weather varied independently.

use super::*;
use super::tests::{Scratch, sky_turn};
use crate::develop::{Area, Mosaic, demosaic};
use crate::stars::tests::{Rng, add_star};

const W: usize = 540;
const H: usize = 360;
const WB: [f32; 3] = [1.65, 1.0, 1.34];
const TERRAIN: [&str; 17] = [
    "sky", "corner", "cliff", "lake", "snow", "rock", "grass", "town", "forest", "equal", "sand", "lit", "ridges", "lit-tree", "backlit", "aurora", "glow",
];

mod short;

struct Scene {
    seed: usize,
    kind: usize,
    mm: usize,
    n: usize,
    orientation: u16,
    ridge: Vec<usize>,
    objects: Vec<Option<[f64; 3]>>,
    glow: f64,
    moon: f64,
    cloud: f64,
    patchy: bool,
    angle: f64,
    clean: bool,
    aurora: bool,
    far: Vec<bool>,
    stars: Vec<(f64, f64, f64)>,
}

impl Scene {
    fn new(seed: usize, rng: &mut Rng) -> Self {
        let kind = seed % 12;
        let mm = 14 + (rng.next() * 37.0) as usize;
        let n = 5 + (rng.next() * 26.0) as usize;
        let orientation = [1, 3, 6, 8][(rng.next() * 4.0) as usize];
        let phase = rng.next() * 6.28;
        let level = 151.0 + rng.next() * 145.0;
        let amp = 8.0 + rng.next() * 37.0;
        let rough = rng.next() * 5.0;
        let period = 23.0 + rng.next() * 68.0;
        let left = rng.next() > 0.5;
        let ridge: Vec<_> = (0..W).map(|x| {
            let u = if left { x } else { W - x - 1 } as f64;
            let waves = (u / period + phase).sin() + 0.24 * (u / 11.0 + phase * 3.0).cos();
            let jitter = rough * (0.6 * (u * 0.73).sin() + 0.4 * rng.normal());
            let y = match kind {
                0 => H as f64,
                1 => 232.0 + u * 0.72 + amp * waves * 0.4 + jitter,
                2 if u < W as f64 * 0.18 => 0.0,
                3 => level.max(210.0) + jitter * 0.2,
                _ => level + amp * waves + jitter,
            };
            y.round().clamp(0.0, H as f64) as usize
        }).collect();
        let mut objects = vec![None; W * H];
        let mut dot = |x: i32, y: i32, rgb| {
            if (0..W as i32).contains(&x) && (0..H as i32).contains(&y) {
                objects[y as usize * W + x as usize] = Some(rgb);
            }
        };
        let trees = match kind {
            0 | 1 | 3 => 0,
            8 => 5,
            _ => (rng.next() * 3.0) as i32,
        };
        for _ in 0..trees {
            let x = 25 + (rng.next() * (W - 50) as f64) as i32;
            let base = ridge[x as usize] as i32 + 10;
            let height = (50.0 + rng.next() * 121.0) as i32;
            let ink = [0.002, 0.003, 0.001];
            for dy in 0..height {
                let r = 1 + (height - dy) / 40;
                for u in -r..=r { dot(x + u, base - dy, ink); }
            }
            for k in 1..10 {
                let side = if k % 2 == 0 { 1 } else { -1 };
                let slope = 0.22 + 0.8 * rng.next();
                let y = base - height * k / 11;
                for u in 0..(height / 3 - k * 2) {
                    let v = y - (slope * u as f64) as i32;
                    dot(x + side * u, v, ink);
                    if k < 6 { dot(x + side * u, v + 1, ink); }
                }
            }
        }
        let houses = match kind { 7 | 11 => 5, 2 | 4 | 6 | 9 => 1, _ => 0 };
        for i in 0..houses {
            let x = if houses > 1 { 48 + i * 108 } else { 190 + (rng.next() * 180.0) as i32 };
            let y = ridge[x as usize] as i32;
            let width = 17 + (rng.next() * 30.0) as i32;
            let height = 22 + (rng.next() * 52.0) as i32;
            for u in -width..=width {
                for j in -height - (width - u.abs()) / 2..40 {
                    let c = if j < -height { [0.008; 3] }
                    else if (u + width) % 17 < 6 && (j + height) % 20 < 8 { [0.46, 0.29, 0.09] }
                    else if kind == 11 { [0.13, 0.10, 0.06] } else { [0.017; 3] };
                    dot(x + u, y + j, c);
                }
            }
            if houses > 1 {
                let x = x - 49;
                for j in -72..50 { dot(x, y + j, [0.004; 3]); }
                for u in -3..=3 {
                    for v in -3..=3 {
                        if u * u + v * v < 11 { dot(x + u, y - 72 + v, [0.92, 0.74, 0.39]); }
                    }
                }
            }
        }
        let stars = (0..320).map(|_| (rng.next() * 600.0 - 30.0, rng.next() * 420.0 - 30.0, 0.06 + rng.next().powi(2) * 0.68)).collect();
        Self {
            seed, kind, mm, n, orientation, ridge, objects, stars, clean: false, aurora: false, far: Vec::new(),
            glow: 0.006 + rng.next() * 0.025,
            moon: if rng.next() < 0.5 { 0.0 } else { 0.013 + 0.027 * rng.next() },
            cloud: rng.next() * 0.011,
            patchy: rng.next() > 0.5,
            angle: 0.30 + rng.next() * 0.29,
        }
    }

    fn sky(&self, x: f64, y: f64, time: f64) -> (f64, f64) {
        let haze = (x / 39.0 + y / 22.0 + time * 0.13).sin();
        let cloud = if self.patchy { (haze * (y / 13.0 - x / 43.0).cos()).max(0.0) } else { 0.5 + 0.5 * haze };
        (0.014 + self.glow * (y / H as f64).powi(2) + self.moon * (1.0 - x / 1290.0) + self.cloud * cloud, 1.0 - 0.4 * cloud)
    }

    fn surface(&self, x: usize, y: usize) -> Option<[f64; 3]> {
        if let Some(rgb) = self.objects[y * W + x] { return Some(rgb); }
        if y < self.ridge[x] { return None; }
        let (u, v) = (x as f64, y as f64);
        let texture = (u / 6.0 + v * 0.48).sin() * (v * 0.17 - u * 0.45).cos();
        let level = match self.kind {
            1 | 6 | 8 => 0.003 + texture * 0.001,
            3 => 0.008,
            4 if y - self.ridge[x] < 35 => 0.11,
            5 => 0.094 + 0.027 * texture,
            9 => self.sky(u, self.ridge[x] as f64, 0.0).0,
            10 => 0.083,
            11 => 0.078 + 0.021 * texture,
            _ => 0.008 + 0.002 * texture,
        };
        Some([level * 1.08, level, level * 0.88])
    }

    fn measure(&self, rng: &mut Rng) -> (usize, bool) {
        let scratch = Scratch::new(&format!("scene-{}", self.seed));
        let (w, h) = if self.orientation >= 5 { (H, W) } else { (W, H) };
        // Independent of the mask's coordinate conversion.
        let index = |x: usize, y: usize| match self.orientation {
            1 => y * W + x,
            3 => (H - 1 - y) * W + W - 1 - x,
            6 => (W - 1 - x) * H + y,
            8 => x * H + H - 1 - y,
            _ => unreachable!(),
        };
        let area = Area { x: 0, y: 0, width: w, height: h };
        let scene: Vec<_> = (0..W * H).map(|p| self.surface(p%W, p / W)).collect();
        let frames: Vec<_> = (0..self.n).map(|i| {
            let time = i as f64 - (self.n / 2) as f64;
            let turn = sky_turn(self.angle * time, self.mm as f64 / 36.0 * W as f64, 270.0, 180.0);
            let mut field = Plane::new(W, H);
            for &(u, v, power) in &self.stars {
                let (x, y) = turn.apply((u, v));
                if x > -6.0 && y > -6.0 && x < (W + 6) as f64 && y < (H + 6) as f64 {
                    add_star(&mut field, x, y, power, 1.26);
                }
            }
            let mut data = vec![0; W * H];
            for (p, surface) in scene.iter().enumerate() {
                let (x, y) = (p%W, p / W);
                let j = index(x, y);
                let c = [[0, 1],[1, 2]][j / w%2][j%w%2];
                let flux = if let Some(rgb) = surface {
                    let reflection = if self.kind == 3 {
                        let mirror = (self.ridge[x] * 2).saturating_sub(y);
                        field.at(x, mirror.min(H - 1)) as f64 * 0.39
                    } else { 0.0 };
                    rgb[c] + reflection
                } else {
                    let (light, k) = self.sky(x as f64, y as f64, time);
                    let arc = if self.aurora {
                        let lane = (x as f64 / 51. + time * 0.06).sin() * 33. + 120.;
                        0.09 * (-((y as f64 - lane) / 32.).powi(2)).exp() * [0.3, 1.0, 0.55][c]
                    } else { 0. };
                    light * [0.76, 1.0, 1.21][c] + field.data[p] as f64 * k + arc
                };
                let signal = flux * 14848.0 / WB[c] as f64;
                let noise = if self.clean { 0.0 } else { rng.normal() * (signal * 1.65 + 24.0).sqrt() };
                data[j] = (512.0 + signal + noise).round().clamp(0.0, 16383.0) as u16;
            }
            let sensor = Mosaic { data: &data, width: w, height: h, pattern:[[0, 1],[1, 2]], black:[[512.0; 2];2], white:[[15360.0; 2];2], active: area };
            let image = demosaic(&sensor, area, WB, &HotPixels::default());
            let dev = Developed { image, white_balance: WB, xyz_to_camera: None, orientation: self.orientation, make: String::new(), model: String::new() };
            prepare_developed(dev, &scratch.0.join(format!("{i}")), &picture::settings(h)).unwrap()
        }).collect();
        let layers = integrate(&frames, |_, _|true).unwrap();
        let mut errors = Rgb::new(W, H);
        let mut output = Rgb::new(W, H);
        let mut wrong = 0;
        for (p, truth) in scene.iter().enumerate() {
            let j = index(p%W, p / W);
            let sky = layers.mask.data[j] != 0;
            let miss = truth.is_none() != sky;
            wrong += miss as usize;
            errors.data[3 * p..][..3].copy_from_slice(&[miss as u8 * 255, sky as u8 * 140, truth.is_none() as u8 * 105]);
            let src = if sky { &layers.sky } else { &layers.ground };
            output.data[3 * p..][..3].copy_from_slice(&src.data[3 * j..][..3]);
        }
        let check = layers.check_border;
        if !self.far.is_empty() {
            let mut lost = 0;
            let mut total = 0;
            for (p, &far) in self.far.iter().enumerate() {
                if far {
                    total += 1;
                    lost += (layers.mask.data[index(p % W, p / W)] != 0) as usize;
                }
            }
            eprintln!("ridge {} visible {} lost {}", self.seed, total, lost);
        }
        if matches!(self.kind, 14 | 16) {
            let look = crate::color::Look::camera(WB, None, 0.8);
            let clipped = highlights::reference(&output);
            let rendered = highlights::render(&output, &look, &clipped, true);
            let mut lights = 0;
            for (px, &level) in rendered.data.chunks_exact(3).zip(&clipped) {
                if level == 255 {
                    lights += 1;
                    assert_eq!(px, [65535; 3]);
                }
            }
            assert!(lights > 0);
        }
        eprintln!("scene {} {} {}mm n={} turn={} aligned={} moon={:.3} cloud={:.3} patchy={} wrong={} accuracy={:.4} check={} fallback={:?}",
            self.seed, TERRAIN[self.kind], self.mm, self.n, self.orientation, layers.aligned, self.moon, self.cloud, self.patchy, wrong,
            100.0 - wrong as f64 * 100.0 / (W * H) as f64, check, layers.warning);
        if let Some(dir) = std::env::var_os("NIGHTSCAPE_DRAWINGS") {
            let display = crate::color::to_srgb16(&output, &crate::color::Look::camera(WB, None, 1.6));
            let image = Rgb { width: W, height: H, data: display.data.iter().map(|v| (v >> 8) as u8).collect() };
            for (suffix, img) in [("", image), ("-errors", errors)] {
                crate::output::write_jpeg(&img, &Path::new(&dir).join(format!("seed-{}{suffix}.jpg", self.seed)), 98, None).unwrap();
            }
        }
        (wrong, check)
    }
}

#[test]
fn varied_skylines() {
    let option = |key, default| std::env::var(key).ok().map(|s| s.parse::<usize>().unwrap()).unwrap_or(default);
    let first = option("NIGHTSCAPE_FIRST", 120);
    let count = option("NIGHTSCAPE_COUNT", 12);
    assert!(count > 0);
    let mut good = 0;
    let mut silent = 0;
    for seed in first..first + count {
        let mut rng = Rng((seed as u64 + 1) * 7919);
        let (wrong, check) = Scene::new(seed, &mut rng).measure(&mut rng);
        good += (wrong * 100 <= W * H) as usize;
        silent += (wrong * 20 > W * H && !check) as usize;
    }
    assert!(good * 10 >= count * 9 && silent == 0, "{good}/{count} within 1%, {silent} unreported over 5%");
}
