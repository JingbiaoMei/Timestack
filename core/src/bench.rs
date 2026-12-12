//! Timings for the step 0 test app.
//!
//! Each function returns a JSON object, so the Android app and the desktop `bench` example report the
//! same fields. Times are wall-clock milliseconds; "median" means the middle of a few runs.

use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;
use std::time::Instant;

use rayon::prelude::*;
use serde_json::{Value, json};

use crate::decode::{self, Kind};
use crate::image::Rgb;
use crate::warp::{self, Affine};
use crate::{blend, integrate};

/// The synthetic frame size: a 61 MP full-frame sensor (Sony A7CR / A7R V).
pub const FRAME_W: usize = 9504;
pub const FRAME_H: usize = 6336;

/// Frames decoded at once in the parallel timings: one per core, at most 8.
pub fn parallel_frames() -> usize {
    rayon::current_num_threads().clamp(1, 8)
}

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1e3
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    v[v.len() / 2]
}

fn round(v: f64, places: i32) -> f64 {
    let p = 10f64.powi(places);
    (v * p).round() / p
}

/// A synthetic 16-bit frame with texture, so nothing is constant.
pub fn synthetic_frame(w: usize, h: usize) -> Rgb<u16> {
    let mut img = Rgb::<u16>::new(w, h);
    img.data.par_chunks_mut(w * 3).enumerate().for_each(|(y, row)| {
        for (i, v) in row.iter_mut().enumerate() {
            *v = ((i * 31 + y * 17) & 0x3FFF) as u16;
        }
    });
    img
}

/// Times decoding one file held in memory, picking the method from its first bytes.
pub fn bench_file(bytes: &[u8]) -> Value {
    let kind = decode::detect(bytes);
    let result = match kind {
        Kind::Jpeg => bench_jpeg(bytes),
        Kind::Raw => bench_raw(bytes),
        Kind::Heif | Kind::Png => Err(format!("{} files are decoded by the platform, not the engine", kind.name())),
    };
    let mut v = result.unwrap_or_else(|e| json!({ "error": e }));
    v["kind"] = json!(kind.name());
    v["size_mb"] = json!(round(bytes.len() as f64 / 1e6, 1));
    v
}

/// JPEG: one decode, `parallel_frames()` decodes at once, and a star-trail run (decode + lighten).
pub fn bench_jpeg(bytes: &[u8]) -> Result<Value, String> {
    let mut times = Vec::new();
    let mut size = (0, 0);
    for _ in 0..3 {
        let t = Instant::now();
        let img = decode::decode_jpeg(bytes)?;
        times.push(ms(t));
        size = (img.width, img.height);
    }
    let p = parallel_frames();
    let t = Instant::now();
    let frames: Vec<Rgb<u8>> = (0..p).into_par_iter().map(|_| decode::decode_jpeg(bytes)).collect::<Result<_, _>>()?;
    let parallel_s = t.elapsed().as_secs_f64();
    drop(frames);

    // Star trails: decode `p` frames at a time and lighten-blend them into one image.
    let batches = 2;
    let mut acc = vec![0u8; size.0 * size.1 * 3];
    let t = Instant::now();
    for _ in 0..batches {
        let batch: Vec<Rgb<u8>> = (0..p).into_par_iter().map(|_| decode::decode_jpeg(bytes)).collect::<Result<_, _>>()?;
        for frame in &batch {
            blend::max_into(&mut acc, &frame.data);
        }
    }
    let trails_fps = (p * batches) as f64 / t.elapsed().as_secs_f64();
    Ok(json!({
        "width": size.0,
        "height": size.1,
        "megapixels": round((size.0 * size.1) as f64 / 1e6, 1),
        "decode_ms": round(median(times), 1),
        "parallel": { "frames": p, "frames_per_s": round(p as f64 / parallel_s, 2) },
        "star_trails": {
            "frames": p * batches,
            "frames_per_s": round(trails_fps, 2),
            "minutes_for_300_frames": round(300.0 / trails_fps / 60.0, 2),
        },
    }))
}

/// Raw: decode (twice), bilinear demosaic, and up to 4 decodes at once.
pub fn bench_raw(bytes: &[u8]) -> Result<Value, String> {
    let t = Instant::now();
    decode::init_raw();
    let init_ms = ms(t);
    let source = rawler::rawsource::RawSource::new_from_slice(bytes);
    let mut times = Vec::new();
    let mut frame = None;
    for _ in 0..2 {
        let t = Instant::now();
        let f = decode::decode_raw_source(&source)?;
        times.push(ms(t));
        frame = Some(f);
    }
    let frame = frame.expect("decoded twice");
    let demosaic_ms = if frame.bayer.is_some() {
        let mut d = Vec::new();
        for _ in 0..2 {
            let t = Instant::now();
            let rgb = decode::demosaic_bilinear(&frame)?;
            d.push(ms(t));
            drop(rgb);
        }
        json!(round(median(d), 1))
    } else {
        Value::Null
    };
    let p = parallel_frames().min(4);
    let t = Instant::now();
    (0..p).into_par_iter().map(|_| decode::decode_raw_source(&source).map(|_| ())).collect::<Result<Vec<()>, _>>()?;
    let parallel_s = t.elapsed().as_secs_f64();
    Ok(json!({
        "camera": format!("{} {}", frame.make, frame.model),
        "width": frame.width,
        "height": frame.height,
        "megapixels": round((frame.width * frame.height) as f64 / 1e6, 1),
        "bits": frame.bits,
        "samples_per_pixel": frame.cpp,
        "cfa": frame.cfa_name,
        "init_ms": round(init_ms, 1),
        "decode_ms": round(median(times), 1),
        "demosaic_ms": demosaic_ms,
        "parallel": { "frames": p, "frames_per_s": round(p as f64 / parallel_s, 2) },
    }))
}

/// Synthetic 61 MP work: alignment warp, lighten blend, and a 20-frame sigma-clipped mean.
pub fn bench_compute() -> Value {
    let (w, h) = (FRAME_W, FRAME_H);
    let src = synthetic_frame(w, h);
    let mut out = Rgb::<u16>::new(w, h);
    let align = Affine::similarity(1.0003, 0.15f32.to_radians(), 4.3, -2.6);
    let mut warp_times = Vec::new();
    for _ in 0..3 {
        let t = Instant::now();
        warp::warp_bilinear(&src, &align, &mut out);
        warp_times.push(ms(t));
    }
    drop(out);

    let frame8: Vec<u8> = src.data.par_iter().map(|&v| (v >> 6) as u8).collect();
    let mut acc = vec![0u8; frame8.len()];
    let mut blend_times = Vec::new();
    for _ in 0..5 {
        let t = Instant::now();
        blend::max_into(&mut acc, &frame8);
        blend_times.push(ms(t));
    }
    drop((frame8, acc));

    // Sigma-clipped mean of 20 frames over a 1 MP tile, scaled up to the whole frame.
    let frames = 20;
    let tile_samples = 1_000_000 * 3;
    let stack: Vec<&[u16]> = (0..frames).map(|f| &src.data[f * 997..f * 997 + tile_samples]).collect();
    let mut mean = vec![0f32; tile_samples];
    let mut clip_times = Vec::new();
    for _ in 0..2 {
        let t = Instant::now();
        integrate::sigma_clip_mean(&stack, 2.5, 2, &mut mean);
        clip_times.push(ms(t));
    }
    let clip_full_ms = median(clip_times) * (w * h * 3) as f64 / tile_samples as f64;

    json!({
        "threads": rayon::current_num_threads(),
        "megapixels": round((w * h) as f64 / 1e6, 1),
        "warp_ms": round(median(warp_times), 1),
        "lighten_blend_ms": round(median(blend_times), 1),
        "sigma_clip": {
            "frames": frames,
            "full_frame_ms": round(clip_full_ms, 0),
            "note": "measured on a 1 MP tile and scaled to the full frame",
        },
    })
}

/// Writes `mb` MB to `dir`, flushes it to storage, then reads it back.
pub fn bench_storage(dir: &Path, mb: usize) -> Result<Value, String> {
    let path = dir.join("nightstack-storage-test.bin");
    let chunk_len = 8 << 20;
    let mut state = 0x9E37_79B9_7F4A_7C15u64;
    let chunk: Vec<u8> = (0..chunk_len)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state as u8
        })
        .collect();
    let chunks = (mb * 1_000_000).div_ceil(chunk_len).max(1);
    let io = |e: std::io::Error| format!("storage: {e}");

    let t = Instant::now();
    let mut f = File::create(&path).map_err(io)?;
    for _ in 0..chunks {
        f.write_all(&chunk).map_err(io)?;
    }
    f.sync_all().map_err(io)?;
    let write_s = t.elapsed().as_secs_f64();
    let dropped = drop_from_cache(&f);
    drop(f);

    let t = Instant::now();
    let mut f = File::open(&path).map_err(io)?;
    let mut buf = vec![0u8; chunk_len];
    let mut total = 0usize;
    loop {
        let n = f.read(&mut buf).map_err(io)?;
        if n == 0 {
            break;
        }
        total += n;
    }
    let read_s = t.elapsed().as_secs_f64();
    drop(f);
    let _ = std::fs::remove_file(&path);

    let mb_total = (chunks * chunk_len) as f64 / 1e6;
    Ok(json!({
        "mb": round(mb_total, 0),
        "write_mb_s": round(mb_total / write_s, 0),
        "read_mb_s": round(total as f64 / 1e6 / read_s, 0),
        "read_after_cache_drop": dropped,
    }))
}

/// Asks the kernel to forget the file's cached pages, so the read test reads storage.
#[cfg(any(target_os = "linux", target_os = "android"))]
fn drop_from_cache(f: &File) -> bool {
    use std::os::fd::AsRawFd;
    // SAFETY: the descriptor is open for the duration of the call.
    unsafe { libc::posix_fadvise(f.as_raw_fd(), 0, 0, libc::POSIX_FADV_DONTNEED) == 0 }
}

#[cfg(not(any(target_os = "linux", target_os = "android")))]
fn drop_from_cache(_: &File) -> bool {
    false
}

/// A repeatable unit of heavy work for the heat test: one 61 MP alignment warp per step.
pub struct Heat {
    src: Rgb<u16>,
    out: Rgb<u16>,
    steps: u64,
}

impl Default for Heat {
    fn default() -> Self {
        Self::new()
    }
}

impl Heat {
    pub fn new() -> Self {
        Self { src: synthetic_frame(FRAME_W, FRAME_H), out: Rgb::new(FRAME_W, FRAME_H), steps: 0 }
    }

    /// Runs one step and returns its time in milliseconds.
    pub fn step(&mut self) -> f64 {
        let t = Instant::now();
        let angle = ((self.steps % 100) as f32 * 0.01).to_radians();
        warp::warp_bilinear(&self.src, &Affine::similarity(1.0, angle, 1.5, -0.7), &mut self.out);
        self.steps += 1;
        ms(t)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jpeg_report_has_the_fields() {
        let v = bench_file(include_bytes!("../tests/data/gradient.jpg"));
        assert_eq!(v["kind"], "jpeg");
        assert_eq!((v["width"].as_u64(), v["height"].as_u64()), (Some(32), Some(24)));
        assert!(v["decode_ms"].as_f64().unwrap() >= 0.0);
        assert!(v["star_trails"]["frames_per_s"].as_f64().unwrap() > 0.0);
    }

    #[test]
    fn unreadable_file_reports_an_error() {
        let v = bench_file(b"II*\0 not really a raw file");
        assert_eq!(v["kind"], "raw");
        assert!(v["error"].is_string());
    }

    #[test]
    fn heif_is_left_to_the_platform() {
        let v = bench_file(b"\0\0\0\x18ftypheic\0\0\0\0");
        assert_eq!(v["kind"], "heif");
        assert!(v["error"].as_str().unwrap().contains("platform"));
    }

    #[test]
    fn storage_round_trip() {
        let dir = std::env::temp_dir().join(format!("nightstack-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let v = bench_storage(&dir, 8).unwrap();
        assert!(v["write_mb_s"].as_f64().unwrap() > 0.0 && v["read_mb_s"].as_f64().unwrap() > 0.0);
        assert!(!dir.join("nightstack-storage-test.bin").exists());
        std::fs::remove_dir(&dir).unwrap();
    }
}
