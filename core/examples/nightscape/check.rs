//! Measure the delivered JPEG over the entire sensor. The mask is only
//! consulted after detection, to audit the alignment stars separately.

use super::*;
use std::fs;
use timestack_core::develop::{HotPixelSearch, develop_fixing};
use timestack_core::output::encode_jpeg;

fn count(label: &str, jpeg: &[u8]) -> Result<(), String> {
    let image = decode_jpeg(jpeg)?;
    let (w, h) = (image.width, image.height);
    let mut plane = Plane::new(w / 2, h / 2);
    let table: Vec<_> = (0..256).map(|i| {
        let v = i as f32 / 255.0;
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    }).collect();
    for y in 0..h / 2 {
        for x in 0..w / 2 {
            let at = |i| table[image.data[3 * i + 1] as usize];
            let i = y * 2 * w + 2 * x;
            plane.data[y * (w / 2) + x] = (at(i) + at(i + 1) + at(i + w) + at(i + w + 1)) * 16384.0;
        }
    }
    let mut found = stars::detect(&plane, &stars::Params { max_stars: usize::MAX, ..Default::default() });
    let mut thirds = [0; 3];
    for s in &found { thirds[(s.x * 3.0 / plane.width as f64) as usize] += 1; }
    let n = found.len();
    let width = if n > 0 { found.select_nth_unstable_by(n / 2, |a, b| a.fwhm.total_cmp(&b.fwhm)).1.fwhm * 2.0 } else { 0.0 };
    println!("{label} {n} stars, thirds {thirds:?}, median width {width:.3}");
    Ok(())
}

pub(super) fn run(files: &[PathBuf], dir: &Path) -> Result<(), String> {
    let work = dir.join(format!("check-{}", std::process::id()));
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    fs::create_dir(&work).map_err(|e| e.to_string())?;
    let result = check(files, dir, &work);
    fs::remove_dir_all(&work).map_err(|e| e.to_string())?;
    result
}

fn check(files: &[PathBuf], dir: &Path, work: &Path) -> Result<(), String> {
    let read = |p: &Path| fs::read(p).map_err(|e| e.to_string());
    let info = nightscape::make(files, work, |_| true)?;
    if let Some(reason) = info["warning"].as_str() { return Err(reason.to_owned()); }
    let out = dir.join("joined.jpg");
    nightscape::save(work, &[], &out, None, 95)?;
    let n = files.len();
    let mut search = HotPixelSearch::default();
    for k in 0..n.min(5) {
        if !search.add_raw(&read(&files[k * (n - 1) / (n.min(5) - 1)])?)? { break; }
    }
    let hot = search.finish();
    let mut detections: Vec<Vec<Star>> = Vec::new();
    let (w, h) = (info["width"].as_u64().unwrap() as usize, info["height"].as_u64().unwrap() as usize);
    for (i, p) in files.iter().enumerate() {
        let dev = develop_fixing(&read(p)?, &hot)?;
        let params = stars::Params { max_stars: usize::MAX, tile: (h / 32).clamp(16, 64), ..Default::default() };
        detections.push(stars::detect(&stars::luminance(&dev.image, 2), &params).iter().map(|s| stars::unbin(s, 2)).collect());
        if i == n / 2 {
            let look = Look::camera(dev.white_balance, dev.xyz_to_camera.as_ref(), info["gain"].as_f64().unwrap() as f32);
            let img = to_srgb16(&dev.image, &look);
            drop(dev);
            let jpeg = encode_jpeg(&Rgb { width: w, height: h, data: img.data.iter().map(|v| (v >> 8) as u8).collect() }, 95, None, None)?;
            drop(img);
            count("Middle", &jpeg)?;
        }
    }
    count("Finished", &read(&out)?)?;
    println!("Raw detections per file {} to {}", detections.iter().map(Vec::len).min().unwrap(),
        detections.iter().map(Vec::len).max().unwrap());
    let params = align::Params::default();
    let lists: Vec<_> = detections.iter().map(|stars| stars.iter().copied().take(stars::Params::default().max_stars).collect()).collect();
    let transforms = align::align_sequence(&lists, n / 2, &params).into_iter().collect::<Result<Vec<_>, _>>()?;
    let mask = read(&work.join("mask"))?;
    let mut columns = vec![0usize; w];
    for row in mask.chunks_exact(w) {
        for (sum, &v) in columns.iter_mut().zip(row) { *sum += (v != 0) as usize; }
    }
    let jump = columns.windows(2).map(|a| a[0].abs_diff(a[1])).max().unwrap();
    let fraction = 100.0 * columns.iter().sum::<usize>() as f64 / (h * w) as f64;
    let (mut matched, mut missed) = (0, 0);
    for s in &lists[n / 2] {
        if lists.iter().zip(&transforms).all(|(list, a)| {
            let (x, y) = a.transform.apply((s.x, s.y));
            list.iter().any(|q| (q.x - x).hypot(q.y - y) <= params.fit)
        }) {
            matched += 1;
            missed += (mask[s.y.round() as usize * w + s.x.round() as usize] == 0) as usize;
        }
    }
    println!("Sky {fraction:.4}%, largest column change {jump}/{h}, check {}", info["check_border"]);
    println!("Bright list matched in all {matched}, outside {missed}");

    // Repeat independently without the bright-star limit. Search by x so
    // this remains practical for tens of thousands of detections.
    for list in &mut detections { list.sort_by(|a, b| a.x.total_cmp(&b.x)); }
    let (mut all, mut outside) = (0, 0);
    for s in &detections[n / 2] {
        if detections.iter().zip(&transforms).all(|(list, a)| {
            let (x, y) = a.transform.apply((s.x, s.y));
            let i = list.partition_point(|q| q.x < x - params.fit);
            list[i..].iter().take_while(|q| q.x <= x + params.fit)
                .any(|q| (q.x - x).hypot(q.y - y) <= params.fit)
        }) {
            all += 1;
            outside += (mask[s.y.round() as usize * w + s.x.round() as usize] == 0) as usize;
        }
    }
    println!("Uncapped matched in all {all}, outside {outside}");
    Ok(())
}
