//! A cold side light gives a smooth crown and wall the same tint as
//! the sky. Both are in front of a bare tree with real openings in it.

use super::*;

fn field(seed: u32) -> (Rgb<u16>, Vec<bool>, [usize; 2]) {
    let (w, h) = (1440, 960);
    let mut image = Rgb::new(w, h);
    let mut truth = vec![false; w * h];
    let mut state = seed;
    let mut draw = |range| {
        state = state.wrapping_mul(1664525).wrapping_add(1013904223);
        ((state >> 8) % range) as i32
    };
    let floor = 690 + draw(80);
    let radius = 90 + draw(64);
    let trunk = w as i32 - radius - draw(60);
    let wall = trunk - radius - 140 - draw(120);
    let roof = floor - 72 - draw(70);
    let spacing = 58 + draw(34);
    let sky = 1100 + draw(900);
    let shade = sky * (27 + draw(30)) / 100;
    for (i, p) in image.data.chunks_exact_mut(3).enumerate() {
        let (x, y) = ((i % w) as i32, (i / w) as i32);
        let x = if seed % 2 == 0 { x } else { w as i32 - x - 1 };
        let limb = (x - trunk).abs();
        let height = y + limb / 2;
        let branch = y >= 160 && (limb < 12 || (limb < 300 && height > 270 && height % spacing < 7));
        let crown = (x - w as i32 + radius / 3).pow(2) + (y - floor + radius).pow(2) < radius.pow(2);
        let building = x >= wall && x < trunk - radius && y >= roof;
        let ground = crown || building || branch || y >= floor;
        truth[i] = ground;
        let noise = draw(25) - 12;
        let value = if y >= floor || branch && !crown && !building {
            160 + draw(560)
        } else if crown || building {
            shade + noise + 75 * (x - wall) / (w as i32 - wall)
        } else {
            sky + noise + y / 4
        } as u16;
        p.copy_from_slice(&[value * 3 / 4, value, value * 5 / 4]);
    }
    let index = |x: i32, y: i32| {
        let x = if seed % 2 == 0 { x as usize } else { w - x as usize - 1 };
        y as usize * w + x
    };
    (image, truth, [index(w as i32 - radius / 3, floor - radius), index(wall + 55, roof + 40)])
}

#[test]
fn cold_foreground_with_openings() {
    let option = |key, default| std::env::var(key).ok().map(|s| s.parse::<u32>().unwrap()).unwrap_or(default);
    let start = option("COLD_FIRST", 130);
    let count = option("COLD_COUNT", 2);
    let mut good = 0;
    for seed in start..start + count {
        let (image, truth, centres) = field(seed);
        let guide = crate::stars::luminance(&image, 2);
        let (mask, check) = textured(&guide, View::new(guide.width, guide.height, 1), &image, 2).unwrap();
        let wrong = truth.iter().zip(&mask.data).filter(|(g, v)| **g != (**v == 0)).count();
        eprintln!("cold {seed} wrong={wrong} check={check}");
        good += (wrong * 100 <= truth.len()) as u32;
        for i in centres { assert_eq!(mask.data[i], 0, "seed {seed}"); }
        assert!(check);
    }
    assert!(count > 0 && good * 10 >= count * 9);
}

#[test]
fn a_ragged_decision_needs_a_check_even_after_smoothing() {
    let mut mask = Plane::new(120, 80);
    mask.data[..40 * 120].fill(255);
    let mut straight = mask.clone();
    assert!(!smooth(&mut straight));
    assert_eq!(mask.data, straight.data);
    for x in (4..116).step_by(4) {
        mask.data[36 * 120 + x] = 0;
        for y in 40..49 { mask.data[y * 120 + x] = 255; }
    }
    assert!(smooth(&mut mask));
    assert_eq!(mask.data, straight.data);
}
