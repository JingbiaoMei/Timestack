//! Finish a nightscape once. Keeping the two sRGB layers makes brush edits
//! independent of the number of input photos, even after the originals are gone.

use super::*;
use super::mask::View;
use crate::color::Look;
use crate::decode::{Kind, decode_jpeg, detect};
use crate::develop::HotPixelSearch;
use crate::{metadata, output};
use serde_json::{Value, json};
use std::fs;

#[path = "fringe.rs"]
mod fringe;

fn storage(e: std::io::Error) -> String {
    format!("Could not read or save the picture. {e}")
}

pub enum Progress {
    Reading(usize, usize),
    Stacking(usize, usize),
    Saving,
}

/// Invert the JPEG transfer curve before averaging. A JPEG has already had
/// its white balance applied.
fn jpeg(bytes: &[u8]) -> Result<Developed, String> {
    let mut image = decode_jpeg(bytes)?;
    if let Some(profile) = metadata::photo_profile(bytes).and_then(|p| crate::profile::ToSrgb::new(&p)) {
        profile.apply_to_u8(&mut image.data);
    }
    let table: Vec<_> = (0..256).map(|i| {
        let v = i as f32 / 255.0;
        let linear = if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
        (linear * 65535.0 + 0.5) as u16
    }).collect();
    let data = image.data.par_iter().map(|&v| table[v as usize]).collect();
    Ok(Developed {
        image: Rgb { width: image.width, height: image.height, data },
        white_balance: [1.0; 3], xyz_to_camera: None, orientation: metadata::orientation(bytes),
        make: String::new(), model: String::new(),
    })
}

pub(super) fn settings(height: usize) -> Settings {
    let mut s = Settings::default();
    // Retain faint stars for the mask even where all the brightest stars
    // are in another part of the picture. Alignment still uses its usual cap.
    s.stars.max_stars = usize::MAX;
    // A tile spanning much of a small sky measures cloud gradients as noise.
    s.stars.tile = s.stars.tile.min((height / s.bin / 16).max(16));
    s
}

/// The caller owns a dedicated scratch directory and removes it on cancellation
/// or failure. After success it can keep it for edits until the picture is closed.
pub fn make(files: &[PathBuf], dir: &Path, mut progress: impl FnMut(Progress) -> bool) -> Result<Value, String> {
    let n = files.len();
    if !(2..=MAX_FRAMES).contains(&n) {
        return Err(format!("Choose 2 to {MAX_FRAMES} photos."));
    }
    fs::create_dir_all(dir).map_err(storage)?;
    let mut search = HotPixelSearch::default();
    let count = n.min(5);
    for k in 0..count {
        let bytes = fs::read(&files[k * (n - 1) / (count - 1)]).map_err(storage)?;
        if detect(&bytes) == Kind::Jpeg || !search.add_raw(&bytes)? { break; }
        if !progress(Progress::Reading(0, n)) { return Err("Cancelled".into()); }
    }
    let hot = search.finish();
    let mut frames = Vec::new();
    let mut is_jpeg = false;
    let mut reference = Vec::new();
    for (i, path) in files.iter().enumerate() {
        let bytes = fs::read(path).map_err(storage)?;
        let compressed = detect(&bytes) == Kind::Jpeg;
        if i > 0 && compressed != is_jpeg {
            return Err("Choose only raw files or only JPEGs.".into());
        }
        is_jpeg = compressed;
        let dev = if compressed { jpeg(&bytes)? } else { develop_fixing(&bytes, &hot)? };
        if i == 0 {
            let details = metadata::developed_exif(&bytes, &format!("Nightscape, {n} photos"), dev.orientation);
            fs::write(dir.join("details"), details).map_err(storage)?;
        }
        drop(bytes);
        if i == n / 2 && !compressed { reference = highlights::reference(&dev.image); }
        let s = settings(dev.image.height);
        frames.push(prepare_developed(dev, &dir.join(format!("frame-{i}")), &s)?);
        if !progress(Progress::Reading(i + 1, n)) { return Err("Cancelled".into()); }
    }
    let layers = integrate(&frames, |a, b| progress(Progress::Stacking(a, b)))?;
    for f in &frames { fs::remove_file(&f.cache).map_err(storage)?; }
    if !progress(Progress::Saving) { return Err("Cancelled".into()); }
    let r = &frames[n / 2];
    let gain = if is_jpeg { 1.0 } else { brightness(&layers) };
    let look = Look::camera(r.white_balance, r.xyz_to_camera.as_ref(), gain);
    if layers.warning.is_none() {
        let mut sky = highlights::render(&layers.sky, &look, &reference, false);
        if !is_jpeg { fringe::clean(&mut sky, &layers.mask); }
        write_cache(&sky, &dir.join("sky"))?;
    }
    drop(layers.sky);
    write_cache(&highlights::render(&layers.ground, &look, &reference, true), &dir.join("ground"))?;
    fs::write(dir.join("mask"), layers.mask.data).map_err(storage)?;
    let info = json!({
        "width": r.width, "height": r.height, "frames": n, "orientation": r.orientation,
        "warning": layers.warning, "check_border": layers.check_border, "aligned": layers.aligned, "gain": gain,
    });
    fs::write(dir.join("picture.json"), info.to_string()).map_err(storage)?;
    Ok(info)
}

/// Aim for a dark sky (about 23% on screen). Sampling the stationary image
/// keeps bright stars from deciding the exposure, even beside a black foreground.
fn brightness(layers: &Layers) -> f32 {
    let mut levels: Vec<_> = layers.ground.data.chunks_exact(3).zip(&layers.mask.data).step_by(59)
        .filter(|(p, m)| p[1] > 0 && (**m != 0 || layers.warning.is_some())).map(|(p, _)| p[1]).collect();
    if levels.is_empty() { return 1.0; }
    let mid = levels.len() / 2;
    (0.044 * 65535.0 / *levels.select_nth_unstable(mid).1 as f32).clamp(0.5, 64.0)
}

/// Strokes are in upright view coordinates, each point a fraction of the
/// respective axis. Radius is a fraction of the longer side. Replaying a shorter
/// list against the original mask undoes whole strokes, including overlaps.
fn paint(mask: &mut [u8], view: View, strokes: &[Value]) -> Result<(), String> {
    for s in strokes {
        let colour = if s["sky"].as_bool().ok_or("Choose sky or ground.")? { 255 } else { 0 };
        let radius = s["radius"].as_f64().ok_or("Missing brush size.")?;
        if !(0.0..=1.0).contains(&radius) { return Err("Invalid brush size.".into()); }
        let radius = (radius * view.w.max(view.h) as f64).max(0.75);
        let mut last = None;
        for p in s["points"].as_array().ok_or("Missing brush points.")? {
            let coord = |i: usize, side: usize| p[i].as_f64().map(|v| v.clamp(0.0, 1.0) * side as f64 - 0.5).ok_or("Invalid brush point.");
            let (x, y) = (coord(0, view.w)?, coord(1, view.h)?);
            let (a, b) = last.unwrap_or((x, y));
            let (dx, dy) = (x - a, y - b);
            let length = dx * dx + dy * dy;
            for j in (y.min(b) - radius) as usize..=((y.max(b) + radius).ceil() as usize).min(view.h - 1) {
                for i in (x.min(a) - radius) as usize..=((x.max(a) + radius).ceil() as usize).min(view.w - 1) {
                    let (u, v) = (i as f64 - a, j as f64 - b);
                    let t = ((u * dx + v * dy) / length.max(1e-10)).clamp(0.0, 1.0);
                    if (u - t * dx).powi(2) + (v - t * dy).powi(2) <= radius * radius {
                        mask[view.index(i, j)] = colour;
                    }
                }
            }
            last = Some((x, y));
        }
    }
    Ok(())
}

/// Save from the cached layers only. Leave the automatic mask untouched.
pub fn save(dir: &Path, strokes: &[Value], out: &Path, preview: Option<&Path>, quality: u8) -> Result<(), String> {
    let info: Value = serde_json::from_slice(&fs::read(dir.join("picture.json")).map_err(storage)?).map_err(|e| e.to_string())?;
    let size = |name: &str| info[name].as_u64().filter(|v| (1..=32768).contains(v)).ok_or("Missing picture size.");
    let (w, h) = (size("width")? as usize, size("height")? as usize);
    let orientation = size("orientation")? as u16;
    let view = View::new(w, h, orientation);
    let mut mask = fs::read(dir.join("mask")).map_err(storage)?;
    if mask.len() != w * h || w * h > 70_000_000 { return Err("Incomplete sky mask.".into()); }
    let details = fs::read(dir.join("details")).map_err(storage)?;
    let mut ground = File::open(dir.join("ground")).map_err(storage)?;
    let mut sky = if info["warning"].is_null() { Some(File::open(dir.join("sky")).map_err(storage)?) } else { None };
    if sky.is_some() { paint(&mut mask, view, strokes)?; }
    let mut image = Rgb::new(w, h);
    for y in (0..h).step_by(256) {
        let end = (y + 256).min(h);
        let g = read_rows(&mut ground, w, y, end)?;
        let s = sky.as_mut().map(|f| read_rows(f, w, y, end)).transpose()?;
        let dst = &mut image.data[y * w * 3..end * w * 3];
        dst.par_chunks_mut(3).enumerate().for_each(|(i, px)| {
            let src = if mask[y * w + i] == 0 { &g } else { s.as_ref().unwrap_or(&g) };
            px.copy_from_slice(&src[i * 3..][..3]);
        });
    }
    if let Some(path) = preview {
        let step = view.w.max(view.h).div_ceil(3072);
        let (pw, ph) = ((view.w / step).max(1), (view.h / step).max(1));
        let mut small = Rgb::new(pw, ph);
        small.data.par_chunks_mut(3).enumerate().for_each(|(i, px)| {
            let (x, y) = (i % pw * step, i / pw * step);
            let mut sum = [0u32; 3];
            for v in y..y + step {
                for u in x..x + step {
                    let p = view.index(u, v);
                    for c in 0..3 { sum[c] += image.data[3 * p + c] as u32; }
                }
            }
            for c in 0..3 { px[c] = (sum[c] / (step * step * 257) as u32) as u8; }
        });
        output::write_jpeg(&small, path, 94, None)?;
        if sky.is_some() && strokes.is_empty() {
            for (i, px) in small.data.chunks_exact_mut(3).enumerate() {
                if mask[view.index(i % pw * step, i / pw * step)] != 0 {
                    for (c, tint) in [36, 166, 255].into_iter().enumerate() {
                        px[c] = ((px[c] as u16 * 2 + tint) / 3) as u8;
                    }
                }
            }
            output::write_jpeg(&small, &dir.join("overlay.jpg"), 94, None)?;
        }
    }
    let tiff = out.extension().is_some_and(|s| s.eq_ignore_ascii_case("tif") || s.eq_ignore_ascii_case("tiff"));
    let partial = out.with_extension("partial");
    let write = || -> Result<(), String> {
        if tiff {
            let mut f = BufWriter::with_capacity(1 << 20, File::create(&partial).map_err(storage)?);
            output::tiff_with_details(&mut f, &image, orientation, None, &details)?;
            f.flush().map_err(storage)?;
        } else {
            let data = image.data.par_iter().map(|&v| (v >> 8) as u8).collect();
            let bytes = output::encode_jpeg(&Rgb { width: w, height: h, data }, quality, None, Some(&details))?;
            fs::write(&partial, bytes).map_err(storage)?;
        }
        fs::rename(&partial, out).map_err(storage)
    };
    let result = write();
    if result.is_err() { let _ = fs::remove_file(partial); }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nightscape::tests::Scratch;

    #[test]
    fn replay_undo_and_rotation() {
        let view = View::new(30, 20, 6);
        let strokes = [
            json!({"sky":true, "radius":0.07, "points":[[0.25, 0.1], [0.25, 0.9]]}),
            json!({"sky":false, "radius":0.08, "points":[[0.25, 0.5]]}),
        ];
        let mut mask = vec![0; 600];
        paint(&mut mask, view, &strokes).unwrap();
        assert_eq!(mask[14 * 30 + 15], 0);
        assert_eq!(mask[14 * 30 + 5], 255);
        assert_eq!(mask[5 * 30 + 5], 0);
        mask.fill(0);
        paint(&mut mask, view, &strokes[..1]).unwrap();
        assert_eq!(mask[14 * 30 + 15], 255);
    }

    #[test]
    fn no_stars_still_saves_the_ground_and_cancellation_stops_early() {
        let scratch = Scratch::new("warnings");
        let dir = &scratch.0;
        let photo = dir.join("photo.jpg");
        output::write_jpeg(&Rgb { width: 90, height: 64, data: vec![93; 90 * 64 * 3] }, &photo, 95, None).unwrap();
        let photos = vec![photo; 4];
        assert!(make(&photos, dir, |_| false).is_err());
        assert!(!dir.join("frame-1").exists());
        for (n, warning) in [(2, "few"), (4, "stars")] {
            let info = make(&photos[..n], dir, |_| true).unwrap();
            assert_eq!(info["warning"], warning);
            let path = dir.join("result.jpg");
            save(dir, &[], &path, None, 95).unwrap();
            assert!(!dir.join("frame-0").exists());
            let data = fs::read(&path).unwrap();
            assert!(data.windows(10).any(|s| s == b"Nightscape"));
            assert!(decode_jpeg(&data).unwrap().data[0].abs_diff(93) < 2);
        }
    }
}
