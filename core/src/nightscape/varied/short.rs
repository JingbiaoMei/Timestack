//! Short runs with little rotation. Test both a continuous skyline and
//! foreground objects through which the sky is visible.

use super::*;

fn scene(seed: usize, rng: &mut Rng, contrast: f64, three: bool, clean: bool) -> Scene {
    let mut scene = Scene::new(seed, rng);
    scene.kind = if contrast > 0.0 { 12 } else { 13 + seed % 4 };
    scene.objects.fill(None);
    scene.clean = clean;
    if contrast > 0.0 { scene.far.resize(W * H, false); }
    scene.aurora = scene.kind == 15;
    scene.n = 6 + (rng.next() * 9.0) as usize;
    scene.mm = 16 + (rng.next() * 20.0) as usize;
    scene.stars.truncate(86 + (rng.next() * 84.0) as usize);
    let travel = 3.0 + 7.0 * rng.next();
    // At the optical axis the rate is the transverse part of the rotation.
    let f = scene.mm as f64 / 36.0 * W as f64;
    scene.angle = (travel / (0.694 * f * (scene.n - 1) as f64)).to_degrees();
    scene.cloud = if contrast > 0.0 { 0.0 } else { 0.003 * rng.next() };
    scene.moon = 0.0;
    scene.glow = if scene.kind == 16 { 0.075 } else { 0.01 * rng.next() };
    let phase = rng.next() * 6.28;
    let height = 180.0 + rng.next() * 34.0;
    for x in 0..W {
        let u = x as f64;
        let y = height + 21.0 * (u / 61.0 + phase).sin() + 6.0 * (u / 16.0 - phase).cos()
            + 2.0 * (u / 5.0 + phase).sin();
        scene.ridge[x] = if contrast > 0.0 { y as usize } else { 286 + (6.0 * (1.0 + (u / 60.0 + phase).sin())) as usize };
        for j in scene.ridge[x]..H {
            let colour = if contrast > 0.0 && j < (274.0 + 14.0 * (u / 53.0 - phase).cos()) as usize {
                let fraction = if three && j > (239.0 + 8.0 * (u / 33.0 + phase).sin()) as usize { 0.57 } else { 1.0 - contrast };
                scene.far[j * W + x] = fraction > 0.57;
                let v = fraction * scene.sky(u, y, 0.0).0;
                [v * 0.76, v, v * 1.21]
            } else { [0.0025, 0.003, 0.002] };
            scene.objects[j * W + x] = Some(colour);
        }
    }
    let mut dot = |x: i32, y: i32, rgb| {
        if (0..W as i32).contains(&x) && (0..H as i32).contains(&y) {
            scene.objects[y as usize * W + x as usize] = Some(rgb);
        }
    };
    let dark = [0.002, 0.0025, 0.003];
    let warm = [0.108, 0.052, 0.017];
    if scene.kind == 13 {
        let x = 170 + (rng.next() * 190.0) as i32;
        for i in 0..242 {
            for dx in -(8 - i / 32)..=(8 - i / 32) { dot(x + dx - i / 10, 308 - i, warm); }
        }
        for i in 0..12 {
            let side = if i % 2 == 0 { 1 } else { -1 };
            let y = 247 - 13 * i;
            let len = 42 + (rng.next() * 78.0) as i32;
            for k in 0..len {
                let xx = x - (308 - y) / 10 + side * k;
                let yy = y - k / 2 - k * k / 340;
                for u in 0..=2 - 2 * k / len { dot(xx, yy + u, warm); }
                if k % 25 == 19 {
                    for j in 0..19 { dot(xx + side * j / 3, yy - j, warm); }
                }
            }
        }
    }
    if scene.kind >= 13 {
        let count = if scene.kind == 14 { 8 } else { 1 };
        for i in 0..count {
            let x = 65 + i * 60 + (rng.next() * 30.0) as i32;
            let radius = 25 + (rng.next() * 22.0) as i32;
            for u in -radius..=radius {
                for v in -radius..=radius {
                    if u * u + v * v <= radius * radius {
                        dot(x + u, 274 + v, if scene.kind == 13 { warm } else { dark });
                    }
                }
            }
            if scene.kind == 14 {
                for u in -6..=6 {
                    for v in -5..=5 { if u * u + v * v < 30 { dot(x + 29 + u, 252 + v, [3.0; 3]); } }
                }
            }
        }
    }
    if scene.kind == 16 {
        for x in 0..130 {
            for y in 218 + x / 6..304 {
                let window = y > 247 && y < 275 && x % 32 < 9;
                dot(x, y, if window { [3.0; 3] } else { [0.048, 0.021, 0.012] });
            }
        }
    }
    scene
}

#[test]
fn distant_ridges() {
    for clean in [true, false] {
        for three in [false, true] {
            for contrast in [5, 10, 20] {
                let seed = 3100 + clean as usize * 100 + three as usize * 30 + contrast;
                let mut rng = Rng(7919 * seed as u64);
                let test = scene(seed, &mut rng, contrast as f64 / 100.0, three, clean);
                let (wrong, check) = test.measure(&mut rng);
                if contrast < 10 {
                    assert!(check, "{seed}: no warning");
                } else {
                    assert!(wrong * 100 <= W * H, "{seed}: {wrong}");
                }
            }
        }
    }
}

#[test]
fn short_sequences() {
    let option = |key, default| std::env::var(key).ok().map(|s| s.parse::<usize>().unwrap()).unwrap_or(default);
    let first = option("SHORT_FIRST", 12000);
    let count = option("SHORT_COUNT", 12);
    let mut good = 0;
    let mut silent = 0;
    for seed in first..first + count {
        let mut rng = Rng(7919 * seed as u64);
        let contrast = if seed % 6 < 2 { if seed % 2 == 0 { 0.10 } else { 0.20 } } else { 0.0 };
        let test = scene(seed, &mut rng, contrast, seed % 3 == 0, false);
        let (wrong, check) = test.measure(&mut rng);
        good += (wrong * 100 <= W * H) as usize;
        silent += (wrong * 20 > W * H && !check) as usize;
    }
    assert!(count > 0 && good * 10 >= count * 9 && silent == 0, "{good}/{count} within 1%, {silent} unreported over 5%");
}
