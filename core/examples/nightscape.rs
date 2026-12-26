//! Nightscape stacking on a desktop (v2, being built).
//!
//! ```text
//! cargo run --release --example nightscape -- [options] RAW...
//!   --out DIR       where results go (default output/nightscape)
//!   --mask FILE     a JPEG the size (or shape) of the photos: white for sky, black for ground;
//!                   with it, the sky and ground stacks are joined into nightscape.tif
//!   --feather PX    how soft the mask's edge is (default 40)
//!   --gain G        brightness of the TIFFs (default 1: as shot)
//!   --look          also save each frame's stars (green: matched, red: not) in DIR/look
//!   --check-join    run automatic Nightscape and count stars over the entire finished JPEG
//!   --align-only    stop after lining the frames up
//!   --keep-cache    keep the developed frames (DIR/cache) for another run
//!   --keep-hot      leave hot pixels in (they are found in the average of up to 5 frames)
//! ```
//!
//! It finds the sensor's hot pixels, develops each raw file into DIR/cache with them smoothed over,
//! finds its stars, lines every frame up with the middle
//! one, stacks the sky (lined up) and the ground (as taken), and saves both as 16-bit sRGB TIFFs
//! with brightened JPEG previews. A JSON report of each step goes to DIR/report.json.

use std::path::{Path, PathBuf};
use std::time::Instant;

use timestack_core::align::{self, Alignment};
use timestack_core::color::{Look, to_srgb16};
use timestack_core::decode::decode_jpeg;
use timestack_core::develop::{HotPixels, find_hot_pixels};
use timestack_core::geometry::Homography;
use timestack_core::image::{Plane, Rgb};
use timestack_core::nightscape::{self, Prepared, Settings};
use timestack_core::output::{write_jpeg, write_tiff16};
use timestack_core::stars::{self, Star};
use serde_json::json;

#[path = "nightscape/check.rs"]
mod check;

fn main() {
    let mut check_join = false;
    let mut out_dir = PathBuf::from("output/nightscape");
    let (mut mask_file, mut feather, mut gain) = (None::<PathBuf>, 40usize, 1.0f32);
    let (mut look, mut align_only, mut keep_cache, mut keep_hot) = (false, false, false, false);
    let mut files = Vec::new();
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let mut value = |name: &str| args.next().unwrap_or_else(|| panic!("{name} needs a value"));
        match a.as_str() {
            "--out" => out_dir = PathBuf::from(value("--out")),
            "--mask" => mask_file = Some(PathBuf::from(value("--mask"))),
            "--feather" => feather = value("--feather").parse().expect("--feather PX"),
            "--gain" => gain = value("--gain").parse().expect("--gain G"),
            "--look" => look = true,
            "--check-join" => check_join = true,
            "--align-only" => align_only = true,
            "--keep-cache" => keep_cache = true,
            "--keep-hot" => keep_hot = true,
            "-h" | "--help" => {
                println!("{}", include_str!("nightscape.rs").lines().skip(2).take(13).map(|l| l.trim_start_matches("//! ")).collect::<Vec<_>>().join("\n"));
                return;
            }
            _ => files.push(PathBuf::from(a)),
        }
    }
    if files.len() < 2 {
        eprintln!("nightscape: give two or more raw files (--help for options)");
        std::process::exit(2);
    }
    if check_join { return check::run(&files,&out_dir).expect("checking the join"); }
    let cache_dir = out_dir.join("cache");
    std::fs::create_dir_all(&cache_dir).expect("make the output folder");
    let settings = Settings::default();
    let mut report = json!({ "files": files.len(), "frames": [] });

    // 1. Hot pixels, from up to 5 frames spread through the sequence.
    let mut hot = HotPixels::default();
    if !keep_hot {
        let t = Instant::now();
        let samples = files.len().min(5);
        let picks: Vec<usize> = (0..samples).map(|k| k * (files.len() - 1) / (samples - 1)).collect();
        let raws: Vec<Vec<u8>> = picks.iter().map(|&i| std::fs::read(&files[i]).unwrap_or_else(|e| panic!("{}: {e}", files[i].display()))).collect();
        match find_hot_pixels(&raws.iter().map(|r| r.as_slice()).collect::<Vec<_>>()) {
            Ok(found) => hot = found,
            Err(e) => println!("Hot pixels not looked for: {e}"),
        }
        println!("{} hot pixels found in {:.2} s\n", hot.len(), t.elapsed().as_secs_f64());
        report["hot_pixels"] = json!(hot.len());
        report["hot_s"] = json!(t.elapsed().as_secs_f64());
    }

    // 2. Develop, find stars, cache.
    let started = Instant::now();
    let mut frames: Vec<(String, Prepared)> = Vec::new();
    for (i, f) in files.iter().enumerate() {
        let name = f.file_name().unwrap().to_string_lossy().into_owned();
        let t = Instant::now();
        let bytes = std::fs::read(f).unwrap_or_else(|e| panic!("{}: {e}", f.display()));
        match nightscape::prepare(&bytes, &cache_dir.join(format!("{i:03}.cache")), &settings, &hot) {
            Ok(p) => {
                println!("{name}: {}x{}, {} stars, {:.2} s", p.width, p.height, p.stars.len(), t.elapsed().as_secs_f64());
                report["frames"].as_array_mut().unwrap().push(json!({ "file": name, "stars": p.stars.len(), "prepare_s": t.elapsed().as_secs_f64() }));
                frames.push((name, p));
            }
            Err(e) => {
                println!("{name}: {e}");
                report["frames"].as_array_mut().unwrap().push(json!({ "file": name, "error": e }));
            }
        }
    }
    report["prepare_s"] = json!(started.elapsed().as_secs_f64());
    if frames.len() < 2 {
        eprintln!("nightscape: fewer than two frames could be read");
        std::process::exit(1);
    }

    // 3. Line up with the middle frame.
    let reference = frames.len() / 2;
    let t = Instant::now();
    let stars: Vec<Vec<Star>> = frames.iter().map(|(_, p)| p.stars.clone()).collect();
    let aligned = align::align_sequence(&stars, reference, &settings.align);
    report["align_s"] = json!(t.elapsed().as_secs_f64());
    report["reference"] = json!(frames[reference].0);
    println!("\nLined up with {} in {:.0} ms:", frames[reference].0, t.elapsed().as_secs_f64() * 1e3);
    let mut transforms: Vec<Option<Homography>> = Vec::new();
    for (i, ((name, _), result)) in frames.iter().zip(&aligned).enumerate() {
        match result {
            Ok(a) => {
                let (dx, dy) = a.transform.apply((frames[reference].1.width as f64 / 2.0, frames[reference].1.height as f64 / 2.0));
                let (cx, cy) = (frames[reference].1.width as f64 / 2.0, frames[reference].1.height as f64 / 2.0);
                let angle = a.transform.scale_and_angle().1.to_degrees();
                println!("  {name}: {} stars matched, {:.2} px rms, centre moves ({:+.1}, {:+.1}) px, turn {angle:+.3} deg", a.matches, a.rms, dx - cx, dy - cy);
                report["frames"][i]["aligned"] = json!({ "matches": a.matches, "rms_px": a.rms, "transform": a.transform.h });
            }
            Err(e) => {
                println!("  {name}: not lined up: {e}");
                report["frames"][i]["aligned"] = json!({ "error": e });
            }
        }
        transforms.push(result.as_ref().ok().map(|a| a.transform));
    }
    if look {
        save_looks(&frames, &aligned, reference, &out_dir.join("look"));
    }
    let finish = |report: &serde_json::Value| {
        std::fs::write(out_dir.join("report.json"), serde_json::to_string_pretty(report).unwrap()).expect("write report.json");
        if !keep_cache {
            let _ = std::fs::remove_dir_all(&cache_dir);
        }
    };
    if align_only {
        finish(&report);
        return;
    }

    // 4. Stack in strips.
    let t = Instant::now();
    let prepared: Vec<Prepared> = frames.iter().map(|(_, p)| p.clone()).collect();
    let stacks = match nightscape::stack(&prepared, &transforms, &settings, |_, _| {}) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("nightscape: {e}");
            std::process::exit(1);
        }
    };
    report["stack_s"] = json!(t.elapsed().as_secs_f64());
    println!("\nStacked {} frames for the sky and {} for the ground in {:.1} s", transforms.iter().flatten().count(), frames.len(), t.elapsed().as_secs_f64());

    // Sharpness: stars in the stacked sky should be no wider than in one frame.
    let median_fwhm = |stars: &[Star]| {
        let mut f: Vec<f32> = stars.iter().map(|s| s.fwhm).collect();
        f.sort_by(f32::total_cmp);
        f.get(f.len() / 2).copied().unwrap_or(0.0)
    };
    let found: Vec<Star> = stars::detect(&stars::luminance(&stacks.sky, settings.bin), &settings.stars).iter().map(|s| stars::unbin(s, settings.bin)).collect();
    let (stacked, single) = (median_fwhm(&found), median_fwhm(&frames[reference].1.stars));
    println!("Star width (FWHM): {stacked:.2} px in the stack, {single:.2} px in the reference frame");
    report["fwhm_px"] = json!({ "stack": stacked, "reference": single });

    // 5. Save.
    let r = &frames[reference].1;
    let look_at = |g: f32| Look::camera(r.white_balance, r.xyz_to_camera.as_ref(), g);
    let preview_gain = auto_gain(&stacks.sky);
    let save = |name: &str, img: &Rgb<u16>| {
        let tiff = out_dir.join(format!("{name}.tif"));
        write_tiff16(&to_srgb16(img, &look_at(gain)), &tiff, r.orientation, None).expect("write the TIFF");
        write_jpeg(&shrink8(&to_srgb16(img, &look_at(preview_gain)), 2400), &out_dir.join(format!("{name}-preview.jpg")), 90, None).expect("write the preview");
        println!("Saved {}", tiff.display());
    };
    save("sky", &stacks.sky);
    save("ground", &stacks.ground);
    if let Some(m) = &mask_file {
        let mask = nightscape::feather(&load_mask(m, stacks.sky.width, stacks.sky.height), feather);
        save("nightscape", &nightscape::blend(&stacks.sky, &stacks.ground, &mask));
    }
    report["preview_gain"] = json!(preview_gain);
    report["total_s"] = json!(started.elapsed().as_secs_f64());
    finish(&report);
}

/// A gain that puts the sky's median at 4% linear (about 22% after the sRGB curve), for previews.
fn auto_gain(img: &Rgb<u16>) -> f32 {
    let mut g: Vec<u16> = img.data.iter().skip(1).step_by(3 * 31).copied().filter(|&v| v > 0).collect();
    if g.is_empty() {
        return 1.0;
    }
    let mid = g.len() / 2;
    let median = *g.select_nth_unstable(mid).1 as f32 / 65535.0;
    (0.04 / median.max(1e-6)).clamp(1.0, 256.0)
}

/// Shrinks to at most `max_side` pixels on the long side (box average) and converts to 8 bits.
fn shrink8(img: &Rgb<u16>, max_side: usize) -> Rgb<u8> {
    let step = img.width.max(img.height).div_ceil(max_side).max(1);
    let (w, h) = (img.width / step, img.height / step);
    let mut out = Rgb::<u8>::new(w, h);
    for y in 0..h {
        for x in 0..w {
            for c in 0..3 {
                let mut sum = 0u64;
                for yy in y * step..(y + 1) * step {
                    for xx in x * step..(x + 1) * step {
                        sum += img.data[(yy * img.width + xx) * 3 + c] as u64;
                    }
                }
                out.data[(y * w + x) * 3 + c] = (sum / (step * step) as u64 / 257) as u8;
            }
        }
    }
    out
}

/// A mask from a JPEG: brightness 0 to 1, scaled to `w` x `h` (nearest pixel).
fn load_mask(path: &Path, w: usize, h: usize) -> Plane<f32> {
    let bytes = std::fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let img = decode_jpeg(&bytes).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let mut mask = Plane::new(w, h);
    for y in 0..h {
        for x in 0..w {
            let (sx, sy) = (x * img.width / w, y * img.height / h);
            let p = &img.data[(sy * img.width + sx) * 3..][..3];
            mask.data[y * w + x] = (p[0] as f32 + p[1] as f32 + p[2] as f32) / (3.0 * 255.0);
        }
    }
    mask
}

/// For each frame, a quick look at its stars: the luminance shrunk and stretched, each star marked
/// green if a reference star lands on it, red if not.
fn save_looks(frames: &[(String, Prepared)], aligned: &[Result<Alignment, String>], reference: usize, dir: &Path) {
    std::fs::create_dir_all(dir).expect("make the look folder");
    let reference_stars = &frames[reference].1.stars;
    for ((name, p), a) in frames.iter().zip(aligned) {
        let step = p.width.div_ceil(1600);
        let (w, h) = (p.width / step, p.height / step);
        let mut img = Rgb::<u8>::new(w, h);
        // The cache holds the frame; read every step-th row.
        let bytes = std::fs::read(&p.cache).expect("read the cache");
        let lum = |x: usize, y: usize| {
            let i = (y * p.width + x) * 6;
            (0..3).map(|c| u16::from_le_bytes([bytes[i + 2 * c], bytes[i + 2 * c + 1]]) as f32).sum::<f32>() / 3.0
        };
        let mut sample: Vec<f32> = (0..2000).map(|k| lum((k * 7919) % p.width, (k * 104729) % p.height)).collect();
        sample.sort_by(f32::total_cmp);
        let (black, top) = (sample[1000], sample[1998]);
        for y in 0..h {
            for x in 0..w {
                let v = ((lum(x * step, y * step) - black) / (top - black).max(1.0) * 8.0).max(0.0).asinh() / 8f32.asinh();
                img.data[(y * w + x) * 3..][..3].fill((v.min(1.0) * 255.0) as u8);
            }
        }
        let predicted: Vec<(f64, f64)> = a.as_ref().map(|a| reference_stars.iter().map(|s| a.transform.apply((s.x, s.y))).collect()).unwrap_or_default();
        for s in &p.stars {
            let hit = predicted.iter().any(|q| (q.0 - s.x).abs() < 2.0 && (q.1 - s.y).abs() < 2.0);
            let colour = if hit { [0, 255, 0] } else { [255, 40, 40] };
            let (cx, cy) = ((s.x / step as f64) as i64, (s.y / step as f64) as i64);
            for d in -4i64..=4 {
                for (x, y) in [(cx + d, cy - 4), (cx + d, cy + 4), (cx - 4, cy + d), (cx + 4, cy + d)] {
                    if x >= 0 && y >= 0 && (x as usize) < w && (y as usize) < h {
                        img.data[(y as usize * w + x as usize) * 3..][..3].copy_from_slice(&colour);
                    }
                }
            }
        }
        write_jpeg(&img, &dir.join(format!("{name}.jpg")), 88, None).expect("write the look");
    }
}
