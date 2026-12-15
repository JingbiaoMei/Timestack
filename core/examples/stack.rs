//! Stacks JPEGs on a desktop, the same way the app does on a phone.
//!
//!     cargo run --release --example stack -- [--mode lighten|comet|mean] [--length FRAMES]
//!         [--out FILE.jpg|FILE.tif] [--quality 1-100] [--preview FILE.jpg] FILE ...
//!
//! Files are stacked in the order given. Prints a JSON report with timings to stdout.

use std::path::{Path, PathBuf};
use std::time::Instant;

use nightstack_core::output::{write_jpeg, write_tiff16};
use nightstack_core::stack::{Mode, Stacker};
use serde_json::json;

fn main() {
    let mut mode = "lighten".to_string();
    let mut length = 30.0f32;
    let mut out = PathBuf::from("stack.jpg");
    let mut quality = 95u8;
    let mut preview: Option<PathBuf> = None;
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
            "-h" | "--help" => {
                eprintln!("usage: stack [--mode lighten|comet|mean] [--length FRAMES] [--out FILE.jpg|.tif] [--quality Q] [--preview FILE.jpg] FILE ...");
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

    let mut stacker = Stacker::new(mode);
    let mut skipped = Vec::new();
    let mut read_s = 0.0;
    let start = Instant::now();
    let mut next = 0;
    while next < files.len() {
        let batch = &files[next..(next + stacker.batch_size()).min(files.len())];
        let t = Instant::now();
        let bytes: Vec<Vec<u8>> = batch.iter().map(|f| std::fs::read(f).unwrap_or_default()).collect();
        read_s += t.elapsed().as_secs_f64();
        for (file, result) in batch.iter().zip(stacker.add_jpegs(&bytes)) {
            if let Err(e) = result {
                skipped.push(json!({ "file": name(file), "error": e }));
            }
        }
        next += batch.len();
        eprint!("\r{next} of {}", files.len());
    }
    eprintln!();
    let stack_s = start.elapsed().as_secs_f64();

    let t = Instant::now();
    let written = if out.extension().is_some_and(|e| e.eq_ignore_ascii_case("tif") || e.eq_ignore_ascii_case("tiff")) {
        stacker.result_u16().ok_or("nothing stacked".to_string()).and_then(|img| write_tiff16(&img, &out, 1))
    } else {
        stacker.result_u8().ok_or("nothing stacked".to_string()).and_then(|img| write_jpeg(&img, &out, quality))
    };
    let write_s = t.elapsed().as_secs_f64();
    if let Some(p) = &preview
        && let Some(img) = stacker.preview(1600)
    {
        write_jpeg(&img, p, 90).unwrap_or_else(|e| eprintln!("preview: {e}"));
    }

    let report = json!({
        "mode": mode.name(),
        "frames": stacker.frames(),
        "size": stacker.size().map(|(w, h)| format!("{w}x{h}")),
        "skipped": skipped,
        "stack_s": round(stack_s),
        "of_which_reading_s": round(read_s),
        "frames_per_s": round(stacker.frames() as f64 / stack_s),
        "write_s": round(write_s),
        "out": out.display().to_string(),
        "out_mb": std::fs::metadata(&out).map(|m| round(m.len() as f64 / 1e6)).ok(),
        "error": written.err(),
    });
    println!("{}", serde_json::to_string_pretty(&report).unwrap());
}

fn name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

fn round(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}
