//! Stacks JPEGs on a desktop, the same way the app does on a phone.
//!
//!     cargo run --release --example stack -- [--mode lighten|comet|mean|latest|darken|median|hdr]
//!         [--line-up] [--length FRAMES] [--out FILE.jpg|FILE.tif] [--quality 1-100] [--preview FILE.jpg]
//!         [--video FILE.y4m] [--video-size 4k|hd] [--fps N] [--plain] [--decode-mb MB]
//!         [--frame-dir DIR] FILE ...
//!
//! `--decode-mb` is the memory decoded photos may use while they wait to be added (1024 unless set):
//! more lets more cores decode at once. `median` (removing passers-by) keeps the decoded photos in
//! `--frame-dir` (the system's temporary folder unless set) and is finished at the end.
//!
//! `--line-up` is for photos taken by hand (mean, median and hdr). Files are stacked in the order given,
//! but for `hdr`, where the exposure in the middle goes first. Prints a JSON report with timings to stdout.
//!
//! `--video` also writes the stack growing, one frame per photo, as uncompressed YUV4MPEG (the frames
//! the app gives the phone's video encoder); with `--plain`, the photos as they are instead (a plain
//! time lapse beside the stack). Players and ffmpeg read it, for example:
//! `ffmpeg -i stack.y4m -c:v libx264 -crf 16 -colorspace bt709 -color_primaries bt709 -color_trc bt709 stack.mp4`.

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;

use timestack_core::output::{write_jpeg, write_tiff16};
use timestack_core::metadata::exposure;
use timestack_core::stack::{Mode, Stacker, middle_exposure};
use timestack_core::video::{FrameMaker, Levels, Yuv420, video_size};
use serde_json::json;

fn main() {
    let mut mode = "lighten".to_string();
    let mut length = 30.0f32;
    let mut out = PathBuf::from("stack.jpg");
    let mut quality = 95u8;
    let mut preview: Option<PathBuf> = None;
    let mut video: Option<PathBuf> = None;
    let mut short_side = 2160;
    let mut fps = 30;
    let mut plain = false;
    let mut line_up = false;
    let mut decode_mb: Option<usize> = None;
    let mut frame_dir: Option<PathBuf> = None;
    let mut files = Vec::new();
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let mut value = |name: &str| args.next().unwrap_or_else(|| panic!("{name} needs a value"));
        match a.as_str() {
            "--mode" => mode = value("--mode"),
            "--length" => length = value("--length").parse().expect("--length FRAMES"),
            "--out" => out = value("--out").into(),
            "--quality" => quality = value("--quality").parse().expect("--quality 1-100"),
            "--preview" => preview = Some(value("--preview").into()),
            "--video" => video = Some(value("--video").into()),
            "--video-size" => {
                short_side = match value("--video-size").as_str() {
                    "4k" => 2160,
                    "hd" => 1080,
                    other => panic!("--video-size 4k or hd, not {other}"),
                }
            }
            "--fps" => fps = value("--fps").parse().expect("--fps N"),
            "--plain" => plain = true,
            "--line-up" => line_up = true,
            "--decode-mb" => decode_mb = Some(value("--decode-mb").parse().expect("--decode-mb MB")),
            "--frame-dir" => frame_dir = Some(value("--frame-dir").into()),
            "-h" | "--help" => {
                eprintln!(
                    "usage: stack [--mode lighten|comet|mean|latest|darken|median|hdr] [--line-up] [--length FRAMES] [--out FILE.jpg|.tif] [--quality Q] [--preview FILE.jpg] [--video FILE.y4m] [--video-size 4k|hd] [--fps N] [--plain] [--decode-mb MB] [--frame-dir DIR] FILE ..."
                );
                return;
            }
            _ => files.push(PathBuf::from(a)),
        }
    }
    if files.is_empty() {
        eprintln!("no files to stack");
        std::process::exit(2);
    }
    let mode = Mode::from_name(&mode, length).unwrap_or_else(|e| {
        eprintln!("{e}");
        std::process::exit(2);
    });

    if mode == Mode::Hdr {
        let exposures: Vec<_> = files.iter().map(|f| std::fs::read(f).ok().and_then(|bytes| exposure(&bytes))).collect();
        files[..=middle_exposure(&exposures)].rotate_right(1);
    }
    let mut stacker = Stacker::new(mode);
    stacker.set_line_up(line_up);
    if let Some(mb) = decode_mb {
        stacker.set_decode_memory(mb << 20);
    }
    if let Some(dir) = &frame_dir {
        stacker.set_frame_dir(dir);
    }
    let mut skipped = Vec::new();
    let mut read_s = 0.0;
    let mut y4m: Option<Y4m> = None;
    let mut video_error: Option<String> = None;
    let mut video_s = 0.0;
    let start = Instant::now();
    let mut next = 0;
    while next < files.len() {
        let batch = &files[next..(next + stacker.batch_size()).min(files.len())];
        let t = Instant::now();
        let bytes: Vec<Vec<u8>> = batch.iter().map(|f| std::fs::read(f).unwrap_or_default()).collect();
        read_s += t.elapsed().as_secs_f64();
        let added = stacker.add_jpegs_then(&bytes, |s, photo| {
            let Some(path) = &video else { return };
            if y4m.is_none() && video_error.is_none() {
                match Y4m::create(path, s, short_side, fps) {
                    Ok(v) => y4m = Some(v),
                    Err(e) => video_error = Some(e),
                }
            }
            if let Some(v) = &mut y4m {
                let t = Instant::now();
                let added = if plain { v.add(photo) } else { v.add(s) };
                if let Err(e) = added {
                    video_error = Some(e);
                    y4m = None;
                }
                video_s += t.elapsed().as_secs_f64();
            }
        });
        for (file, result) in batch.iter().zip(added) {
            if let Err(e) = result {
                skipped.push(json!({ "file": name(file), "error": e }));
            }
        }
        next += batch.len();
        eprint!("\r{next} of {}", files.len());
    }
    eprintln!();
    let video_frames = y4m.as_ref().map(|v| v.frames);
    if let Some(v) = y4m.take()
        && let Err(e) = v.finish()
    {
        video_error = Some(e);
    }
    let stack_s = start.elapsed().as_secs_f64();

    // Removing passers-by is finished at the end, strip by strip; other stacks are done already.
    let t = Instant::now();
    let mut finish_error = None;
    loop {
        match stacker.finish_step() {
            Ok((done, all)) if done < all => eprint!("\rfinishing {}%", done * 100 / all),
            Ok(_) => break,
            Err(e) => {
                finish_error = Some(e);
                break;
            }
        }
    }
    let finish_s = t.elapsed().as_secs_f64();

    let t = Instant::now();
    let written = if out.extension().is_some_and(|e| e.eq_ignore_ascii_case("tif") || e.eq_ignore_ascii_case("tiff")) {
        stacker.result_u16().and_then(|img| write_tiff16(&img, &out, 1, stacker.profile.as_deref()))
    } else {
        stacker.result_u8().and_then(|img| write_jpeg(&img, &out, quality, stacker.profile.as_deref()))
    };
    let write_s = t.elapsed().as_secs_f64();
    if let Some(p) = &preview
        && let Some(img) = stacker.preview(1600)
    {
        write_jpeg(&img, p, 90, stacker.profile.as_deref()).unwrap_or_else(|e| eprintln!("preview: {e}"));
    }

    let report = json!({
        "mode": mode.name(),
        "frames": stacker.frames(),
        "size": stacker.size().map(|(w, h)| format!("{w}x{h}")),
        "skipped": skipped,
        "moved_px": stacker.fitted().iter().map(|f| round(f.moved as f64)).collect::<Vec<_>>(),
        "blurred": stacker.blurred().len(),
        "stack_s": round(stack_s),
        "of_which_reading_s": round(read_s),
        "frames_per_s": round(stacker.frames() as f64 / stack_s),
        "finish_s": round(finish_s),
        "write_s": round(write_s),
        "out": out.display().to_string(),
        "out_mb": std::fs::metadata(&out).map(|m| round(m.len() as f64 / 1e6)).ok(),
        "error": finish_error.or(written.err()),
        "video": video.map(|p| json!({
            "out": p.display().to_string(),
            "frames": video_frames,
            "making_frames_s": round(video_s),
            "ms_per_frame": video_frames.map(|n| round(video_s * 1000.0 / n.max(1) as f64)),
            "error": video_error,
        })),
    });
    println!("{}", serde_json::to_string_pretty(&report).unwrap());
}

/// An uncompressed YUV4MPEG video: a text header, then each frame's Y, U and V planes.
struct Y4m {
    out: BufWriter<File>,
    maker: FrameMaker,
    frames: usize,
}

impl Y4m {
    fn create(path: &Path, s: &Stacker, short_side: usize, fps: u32) -> Result<Y4m, String> {
        let (w, h) = s.size().ok_or("nothing stacked")?;
        let (vw, vh) = video_size(w, h, short_side).ok_or(format!("{w}x{h} is too small for a video"))?;
        let maker = FrameMaker::new(w, h, vw, vh)?.with_profile(s.profile.as_deref());
        let mut out = BufWriter::with_capacity(1 << 22, File::create(path).map_err(|e| format!("{}: {e}", path.display()))?);
        writeln!(out, "YUV4MPEG2 W{vw} H{vh} F{fps}:1 Ip A1:1 C420jpeg XCOLORRANGE=LIMITED").map_err(|e| e.to_string())?;
        Ok(Y4m { out, maker, frames: 0 })
    }

    fn add(&mut self, s: &impl Levels) -> Result<(), String> {
        let Yuv420 { y, u, v, .. } = self.maker.frame(s).ok_or("the photos changed size")?;
        let mut write = || -> std::io::Result<()> {
            self.out.write_all(b"FRAME\n")?;
            self.out.write_all(&y)?;
            self.out.write_all(&u)?;
            self.out.write_all(&v)
        };
        write().map_err(|e| format!("writing the video: {e}"))?;
        self.frames += 1;
        Ok(())
    }

    fn finish(mut self) -> Result<(), String> {
        self.out.flush().map_err(|e| format!("writing the video: {e}"))
    }
}

fn name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

fn round(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}
