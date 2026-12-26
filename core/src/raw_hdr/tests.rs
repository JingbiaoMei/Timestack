use super::*;
use crate::decode::decode_jpeg;
use crate::develop::{Area, HotPixels, Mosaic, demosaic};
use crate::output::encode_jpeg;
use crate::stack::{Mode, Stacker};

const W: usize = 960;
const H: usize = 640;
const WB: [f32; 3] = [2.0, 1.0, 1.6];
const LIGHT: [f32; 5] = [1.0, 0.125, 0.37, 2.9, 8.0];
const SHIFT: [(f32, f32); 5] = [(0.0, 0.0), (6.2, -3.4), (-3.7, 4.0), (5.0, 2.0), (-6.5, 1.3)];

/// Camera RGB at the middle exposure. A coloured sky rising through each sensor limit,
/// a much brighter sun, a dark textured foreground and one moving red subject.
fn scene(x: f32, y: f32, frame: usize) -> [f32; 3] {
    if y < 200.0 {
        let r2 = (x - 301.0).powi(2) + (y - 128.0).powi(2);
        let sun = 6.2 * (-r2 / 1300.0).exp();
        let sky = 0.18 + 1.45 * (x / W as f32).powi(2);
        return [(sky * 0.82 + sun) / WB[0], sky + sun, (sky * 1.24 + sun) / WB[2]];
    }
    let subject = 120.0 + 130.0 * frame as f32;
    if (subject..subject + 50.0).contains(&x) && (355.0..423.0).contains(&y) {
        return [0.35, 0.07, 0.02];
    }
    let tile = ((x / 39.0).floor() * 7.3 + (y / 24.0).floor() * 2.3).sin();
    let v = (0.008 + 0.09 * (x / W as f32).powi(2)) * (1.0 + 0.45 * tile + 0.15 * (x * 0.19 + y * 0.07).cos());
    [v * 0.48, v, v * 0.54]
}

fn capture(i: usize) -> Developed {
    let (dx, dy) = SHIFT[i];
    let pattern = [[0, 1], [1, 2]];
    let mut seed = i as u32 + 998231;
    let mut uniform = || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (seed >> 8) as f32 / 16777216.0
    };
    let data: Vec<u16> = (0..W * H).map(|p| {
        let (x, y) = (p % W, p / W);
        let c = pattern[y % 2][x % 2];
        let signal = scene(x as f32 - dx, y as f32 - dy, i)[c] * LIGHT[i] * 15000.0;
        let noise = ((0..12).map(|_| uniform()).sum::<f32>() - 6.0) * (signal * 0.5 + 16.0).sqrt();
        (512.0 + signal + noise).round().min(15512.0) as u16
    }).collect();
    let active = Area { x: 0, y: 0, width: W, height: H };
    let mosaic = Mosaic { data: &data, width: W, height: H, pattern, black: [[512.0; 2]; 2], white: [[15512.0; 2]; 2], active };
    Developed {
        image: demosaic(&mosaic, active, WB, &HotPixels::default()), white_balance: WB,
        xyz_to_camera: None, orientation: 1, make: "Camera".into(), model: "Test".into(),
    }
}

fn display(image: &Rgb<f32>, gain: f32) -> Rgb<u8> {
    render(image, &Look::camera(WB, None, gain))
}

#[test]
fn handheld_bayer_bracket() {
    let exact = Rgb {
        width: W, height: H,
        data: (0..W * H).flat_map(|i| scene((i % W) as f32, (i / W) as f32, 0).map(|v| v * WHITE)).collect(),
    };
    let mut oracle = Fusion::new(W, H);
    let mut jpeg = Stacker::new(Mode::Hdr);
    jpeg.set_line_up(true);
    let mut hdr = RawHdr::new(&std::env::temp_dir(), true).unwrap();
    let mut single = Vec::new();
    for (i, &gain) in LIGHT.iter().enumerate() {
        let raw = capture(i);
        oracle.add(&display(&exact, gain), None, None);
        let pixels = Rgb { width: W, height: H, data: raw.image.data.iter().map(|&v| v as f32).collect() };
        let encoded = encode_jpeg(&display(&pixels, 1.0), 95, None, None).unwrap();
        jpeg.add(&decode_jpeg(&encoded).unwrap()).unwrap();
        single.push(pixels);
        // Shutter times rounded in EXIF. The photo should correct them.
        hdr.add_frame(raw, Some((gain.log2() * 2.0).round() as f64 / 2.0)).unwrap();
        assert!((hdr.frames[i].exposure / gain - 1.0).abs() < 0.035, "frame {i}: {}", hdr.frames[i].exposure);
    }
    let finish = |h: &mut RawHdr, linear| loop {
        let (done, all) = h.finish_step(linear).unwrap();
        if done == all { break; }
    };
    finish(&mut hdr, true);
    // Compare log light in the common field. Give each single the known movement and
    // exposure, even where the merge had to recover them from noisy photos.
    let error = |image: &Rgb<f32>, gain: f32, (dx, dy): (f32, f32)| {
        let mut sum = 0.0f64;
        for y in 10..H - 10 {
            for x in 10..W - 10 {
                for c in 0..3 {
                    let v = image.row((y as f32 + dy).round() as usize)[(x as f32 + dx).round() as usize * 3 + c] / gain;
                    let want = exact.row(y)[3 * x + c];
                    sum += ((v + 32.0) / (want + 32.0)).log2().abs() as f64;
                }
            }
        }
        sum / ((W - 20) * (H - 20) * 3) as f64
    };
    let merged = error(&hdr.linear, 1.0, SHIFT[0]);
    let singles: Vec<_> = (0..5).map(|i| error(&single[i], LIGHT[i], SHIFT[i])).collect();
    eprintln!("Mean absolute error in stops: {merged:.4}, singles {singles:.4?}");
    assert!(singles.iter().all(|&e| merged < e));
    // No second subject. Check every position, including the reference, away from the border.
    for i in 0..5 {
        for y in 361..416 {
            for x in 126 + 130 * i..164 + 130 * i {
                let red = hdr.linear.row(y)[3 * x] / WHITE;
                assert_eq!(red > 0.2, i == 0, "red {red} at {x},{y}");
            }
        }
    }
    // Colour through the clipping transitions, including the sun. Compare averaged
    // RGB ratios over small patches with the known sky.
    for x in (20..W - 20).step_by(5) {
        let patch = |img: &Rgb<f32>, c| (122..135).map(|y| img.row(y)[3 * x + c]).sum::<f32>();
        for c in [0, 2] {
            let ratio = |img| patch(img, c) / patch(img, 1);
            let d = ratio(&hdr.linear) / ratio(&exact) - 1.0;
            assert!(d.abs() < 0.05, "colour {c} at {x}: {d}");
        }
    }
    finish(&mut hdr, false);
    let target = oracle.result_u8();
    let distance = |p: Rgb<u8>| p.data.iter().zip(&target.data).map(|(a, b)| a.abs_diff(*b) as f64).sum::<f64>() / target.data.len() as f64;
    let (raw, jpeg) = (distance(hdr.result_u8().unwrap()), distance(jpeg.result_u8().unwrap()));
    eprintln!("Mean display error: raw {raw:.3}, JPEG {jpeg:.3}");
    assert!(raw < jpeg);
}

#[test]
fn no_magenta_when_even_the_shortest_exposure_clips() {
    let frame = |exposure| Frame { exposure, sharp: 1.0, noise: [(1.0, 4.0); 3], inside: vec![0..1] };
    let frames = [frame(1.0), frame(0.25)];
    let mut pixel = [0.0; 3];
    for shortest in [[45000, 65535, 56250], [65535; 3]] {
        merge::strip(&mut pixel, 1, &frames, &[vec![65535; 3], shortest.to_vec()], 0, 0, WB);
        for c in 0..3 {
            assert!((pixel[c] * WB[c] - WHITE * 4.0).abs() < 1.0, "{pixel:?}");
        }
    }
}

#[test]
fn invalid_inputs_and_cancellation_leave_no_cache() {
    let mut hdr = RawHdr::new(&std::env::temp_dir(), false).unwrap();
    let cache = hdr.file.path().to_owned();
    assert!(hdr.add(b"not a photo").is_err());
    assert!(hdr.finish_step(false).is_err());
    assert!(hdr.size().is_none());
    hdr.add_frame(capture(0), None).unwrap();
    assert!(hdr.result_u8().is_err());
    assert!(hdr.result_u16().is_err());
    assert!(cache.exists());
    drop(hdr);
    assert!(!cache.exists());
}

fn branch(x: usize, y: usize, shift: f32) -> f32 {
    if y >= 128 { return 0.06; }
    let k = x / 32;
    let width = 1 + k % 6;
    let wind = if k % 2 == 0 { shift * 0.6 } else { 0.0 };
    let d = (x % 32) as f32 - 16.0 - 4.0 * (y as f32 * 0.05).sin() + shift + wind;
    let edge = |d: f32| 0.5 + 0.5 * (1.25 * d).tanh();
    let coverage = edge(d + width as f32 * 0.5) - edge(d - width as f32 * 0.5);
    2.25 - 2.20 * coverage
}

const BRACKET: [(f32, f32); 5] = [(1.0, 0.0), (0.125, -0.5), (0.375, 0.3), (2.5, -0.7), (8.0, 0.4)];

/// Sample a branch after a small optical blur. Supplying camera RGB directly leaves
/// a known residual error after alignment, independent of the feature matcher.
#[test]
fn branches_against_a_clipped_sky() {
    let (w, h) = (384, 160);
    let scene = |shift| Rgb {
        width: w, height: h,
        data: (0..w * h).flat_map(|i| WB.map(|v| branch(i % w, i / w, shift) * WHITE / v)).collect(),
    };
    let exact = scene(0.0);
    let mut hdr = RawHdr::new(&std::env::temp_dir(), false).unwrap();
    let mut oracle = Fusion::new(w, h);
    for (gain, shift) in BRACKET {
        let image = Rgb { width: w, height: h, data: scene(shift).data.iter().map(|v| (v * gain).round() as u16).collect() };
        hdr.add_frame(Developed {
            image, white_balance: WB, xyz_to_camera: None, orientation: 1,
            make: "Camera".into(), model: "Branches".into(),
        }, Some(gain.log2() as f64)).unwrap();
        oracle.add(&display(&exact, gain), None, None);
    }
    let finish = |hdr: &mut RawHdr, linear| loop {
        let (done, total) = hdr.finish_step(linear).unwrap();
        if done == total { break; }
    };
    finish(&mut hdr, true);
    let mut error = 0.0;
    let mut cast = 0.0f32;
    let mut samples = 0;
    let mut holes = 0;
    for y in 4..120 {
        for x in 0..w {
            let at = (y * w + x) * 3;
            let p = &hdr.linear.data[at..at + 3];
            let want = exact.data[at + 1];
            if want > 2.1 * WHITE && p[1] < 1.4 * WHITE { holes += 1; }
            if (0.08 * WHITE..2.24 * WHITE).contains(&want) {
                error += (p[1] - want).abs() / WHITE;
                samples += 1;
            }
            for c in [0, 2] {
                cast = cast.max((p[c] * WB[c] - p[1]).abs() / WHITE);
            }
        }
    }
    finish(&mut hdr, false);
    let got = hdr.result_u8().unwrap();
    let want = oracle.result_u8();
    let n = 120 * w * 3;
    let display = got.data[..n].iter().zip(&want.data).map(|(a, b)| a.abs_diff(*b) as f32).sum::<f32>() / n as f32;
    let fringe = got.data[..n].chunks_exact(3).map(|p| p[0].abs_diff(p[1]).max(p[2].abs_diff(p[1]))).max().unwrap();
    let error = error / samples as f32;
    eprintln!("Branch rims: {holes} holes, linear MAE {error:.4}, peak cast {cast:.4}, display MAE {display:.3}, peak fringe {fringe}");
    assert_eq!(holes, 0);
    assert!(error < 0.15);
    assert!(cast < 0.015);
    assert!(display < 3.5);
    assert!(fringe <= 3);
}

#[test]
fn motion_uses_the_longest_clear_exposure_if_the_reference_clips() {
    // All three measurements disagree. The middle exposure has lost just green.
    let mut hdr = RawHdr::new(&std::env::temp_dir(), false).unwrap();
    for (ev, rgb) in [(0.0, [50000, 65535, 56000]), (-2.0, [7000, 9000, 7000]), (-1.0, [24000, 40000, 25000])] {
        let image = Rgb { width: 32, height: 32, data: rgb.repeat(32 * 32) };
        hdr.add_frame(Developed {
            image, white_balance: WB, xyz_to_camera: None, orientation: 1,
            make: "Camera".into(), model: "Motion".into(),
        }, Some(ev)).unwrap();
    }
    hdr.finish_step(true).unwrap();
    assert_eq!(&hdr.linear.row(16)[48..51], &[48000.0, 80000.0, 50000.0]);
}

#[test]
fn opposite_colour_fringes_leave_a_neutral_branch() {
    // A subpixel offset between colours makes one side of the branch pink and
    // the other green. There is also a genuinely coloured patch away from it.
    let mut image = Rgb::new(96, 48);
    for row in image.data.chunks_exact_mut(96 * 3) {
        for (x, p) in row.chunks_exact_mut(3).enumerate() {
            *p.as_mut_array::<3>().unwrap() = match x {
                30..=31 => [222, 194, 222],
                32..=33 => [100; 3],
                34..=35 => [191, 219, 191],
                64..=95 => [71, 108, 153],
                _ => [250; 3],
            };
        }
    }
    let mut fusion = Fusion::new(96, 48);
    fusion.add(&image, None, None);
    let result = finish::picture(&fusion, true, &vec![0; 96 * 48], |v| (v + 0.5) as u8);
    let at = |x: usize| &result.row(24)[x * 3..x * 3 + 3];
    for x in 29..37 {
        assert!(at(x)[0].abs_diff(at(x)[1]) < 5);
    }
    assert!(at(32)[1] < 155 && at(26)[1] > 230);
    assert!(at(80)[2] > at(80)[0] + 70);
}

#[test]
fn motion_and_saturation_do_not_leave_strip_seams() {
    let (w, h) = (48, 36);
    let frame = |exposure| Frame { exposure, sharp: 1.0, noise: [(0.8, 24.0); 3], inside: vec![0..w; h] };
    let frames = [frame(1.0), frame(0.5)];
    let mut data = [vec![32000; w * h * 3], vec![16000; w * h * 3]];
    for y in 12..22 {
        for x in 5..27 { data[1][(y * w + x) * 3] = 4000; }
        for x in 30..39 { data[0][(y * w + x) * 3 + 1] = 65535; }
    }
    let mut whole = vec![0.0; w * h * 3];
    merge::strip(&mut whole, w, &frames, &data, 0, 0, WB);
    let mut pieces = vec![0.0; whole.len()];
    for y in (0usize..h).step_by(4) {
        let start = y.saturating_sub(merge::BORDER);
        let end = (y + 4 + merge::BORDER).min(h);
        let inputs: Vec<_> = data.iter().map(|d| d[start * w * 3..end * w * 3].to_vec()).collect();
        merge::strip(&mut pieces[y * w * 3..(y + 4) * w * 3], w, &frames, &inputs, start, y, WB);
    }
    assert_eq!(pieces, whole);
}

#[test]
fn no_isolated_samples_on_bayer_twigs() {
    let (w, h) = (384, 128);
    let active = Area { x: 0, y: 0, width: w, height: h };
    let pattern = [[0, 1], [1, 2]];
    let mut hdr = RawHdr::new(&std::env::temp_dir(), false).unwrap();
    for (gain, shift) in BRACKET {
        let data: Vec<u16> = (0..w * h).map(|i| {
            let (x, y) = (i % w, i / w);
            let c = pattern[y % 2][x % 2];
            let wind = if x < w / 2 { 0.0 } else { shift * 3.0 };
            let signal = branch(x, y, shift + wind) * gain / WB[c];
            (512.0 + signal * 15000.0).round().min(15512.0) as u16
        }).collect();
        let mosaic = Mosaic { data: &data, width: w, height: h, pattern, black: [[512.0; 2]; 2], white: [[15512.0; 2]; 2], active };
        hdr.add_frame(Developed {
            image: demosaic(&mosaic, active, WB, &HotPixels::default()), white_balance: WB,
            xyz_to_camera: None, orientation: 1, make: "Camera".into(), model: "Branches".into(),
        }, Some(gain.log2() as f64)).unwrap();
    }
    hdr.finish_step(true).unwrap();
    // Map the actual sky level to 255. This is stricter than scaling to DNG white.
    let level = |x, y| {
        let i: usize = (y * w + x) * 3;
        let p = &hdr.linear.data[i..i + 3];
        (0.299 * p[0] * WB[0] + 0.587 * p[1] + 0.114 * p[2] * WB[2]) * 255.0 / (2.25 * WHITE)
    };
    let mut dots = 0;
    for y in 2..h - 2 {
        for x in 2..w - 2 {
            let (mut lo, mut hi) = (f32::MAX, 0.0f32);
            for j in y - 1..=y + 1 {
                for i in x - 1..=x + 1 {
                    if i != x || j != y {
                        lo = lo.min(level(i, j));
                        hi = hi.max(level(i, j));
                    }
                }
            }
            if (level(x, y) - level(x, y).clamp(lo, hi)).abs() > 25.0 { dots += 1; }
        }
    }
    assert_eq!(dots, 0);
}

#[test]
fn burnt_sun_has_a_white_centre_and_retains_steps() {
    // All the re-exposures are white in the core. Even the shortest still
    // separates the steps just outside it.
    let mut hdr = RawHdr::new(&std::env::temp_dir(), false).unwrap();
    let (w, h) = (800usize, 64);
    for gain in [1.0f32, 0.25, 0.5, 2.0, 4.0] {
        let data = (0..w * h).flat_map(|i| {
            let light = match (i % w).abs_diff(w / 2) / 80 {
                0 => 2.5,
                1 => 0.94,
                2 => 0.88,
                3 => 0.82,
                _ => 0.10,
            };
            WB.map(|v| (4.0 * gain * light * WHITE / v).round() as u16)
        }).collect();
        hdr.add_frame(Developed {
            image: Rgb { width: w, height: h, data }, white_balance: WB,
            xyz_to_camera: None, orientation: 1, make: "Camera".into(), model: "Sun".into(),
        }, Some(gain.log2() as f64)).unwrap();
    }
    hdr.style = Some(Style::default());
    loop {
        let (done, total) = hdr.finish_step(false).unwrap();
        if done == total { break; }
    }
    let picture = hdr.result_u8().unwrap();
    let centre = picture.row(32);
    let steps = [400, 520, 600, 680].map(|x| centre[3 * x + 1]);
    assert!(steps[0] >= 253 && steps.windows(2).all(|pair| pair[0] > pair[1]), "{steps:?}");
    assert!(centre[3 * 400..3 * 720].iter().all(|&v| v <= steps[0]));
}

#[test]
fn a_spiky_sun_fades_smoothly_into_its_glow() {
    // In the shortest exposure only the star clips. The middle exposure
    // loses the whole glow, whose light falls gently away from the star.
    let side = 1024;
    let centre = side / 2;
    let draw = |spikes: bool| {
        let scene: Vec<_> = (0..side * side).map(|i| {
            let x = (i % side) as f32 - centre as f32;
            let y = (i / side) as f32 - centre as f32;
            let r = x.hypot(y);
            let glow = (0.75 - r / 800.0).max(0.06);
            if !spikes { return glow; }
            let edge = 72.0 + 100.0 * (4.0 * y.atan2(x)).cos().powi(16);
            glow + 2.0 * ((edge - r) / 16.0).clamp(0.0, 1.0)
        }).collect();
        let mut hdr = RawHdr::new(&std::env::temp_dir(), false).unwrap();
        for gain in [1.0f32, 0.1, 0.316, 3.16, 10.0] {
            let data = scene.iter().flat_map(|&v| {
                WB.map(|w| (10.0 * gain * v * WHITE / w).round() as u16)
            }).collect();
            hdr.add_frame(Developed {
                image: Rgb { width: side, height: side, data }, white_balance: WB,
                xyz_to_camera: None, orientation: 1, make: "Camera".into(), model: "Sun".into(),
            }, Some(gain.log2() as f64)).unwrap();
        }
        hdr.style = Some(Style::default());
        loop {
            let (done, total) = hdr.finish_step(false).unwrap();
            if done == total { break; }
        }
        hdr.result_u8().unwrap()
    };
    let picture = draw(true);
    let plain = draw(false);
    let mut lo = [255; 51];
    let mut hi = [0; 51];
    for ray in 0..32 {
        let (dy, dx) = (ray as f32 * std::f32::consts::TAU / 32.0).sin_cos();
        let sample = |image: &Rgb<u8>| -> [u8; 51] {
            std::array::from_fn(|i| {
                let at = |d: f32| (centre as f32 + d * (i * 8) as f32).round() as usize;
                image.row(at(dy))[3 * at(dx) + 1]
            })
        };
        let levels = sample(&picture);
        let reference = sample(&plain);
        assert_eq!(levels[0], 255);
        assert!(levels[50] < 253);
        assert!(levels.windows(2).all(|p| p[0] >= p[1]), "{ray} {levels:?}");
        for (i, &v) in levels.iter().enumerate() {
            lo[i] = lo[i].min(v);
            hi[i] = hi[i].max(v);
            // Compare with the same slope without the star. Allow one
            // extra level per eight pixels, plus one for quantisation.
            for step in [1, 3] {
                if i < step { continue; }
                let fall = levels[i - step] - v;
                let natural = reference[i - step].saturating_sub(reference[i]);
                assert!(fall <= natural + step as u8 + 1, "{ray} {i} {fall} {natural}");
            }
        }
    }
    // A spike and the gap beside it should have much the same brightness.
    for i in 0..=50 { assert!(hi[i] - lo[i] <= 3, "{i} {hi:?} {lo:?}"); }
}
