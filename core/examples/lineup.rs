//! Lines up photos on the first one, and says which fit, which fit in part and which do not.
//!
//!     cargo run --release --example lineup -- [--out DIR] FILE.jpg ...
//!
//! Prints a JSON report to stdout. With `--out`, also writes each photo lined up on the first, and a
//! map of where it fits (white), where it does not (red) and where that cannot be told (black).

use std::path::PathBuf;
use std::time::Instant;

use serde_json::json;
use timestack_core::decode::decode_jpeg;
use timestack_core::image::Rgb;
use timestack_core::output::write_jpeg;
use timestack_core::register::{DIFFERENT, Detail, Guide, Reference, SAME, Verdict};
use timestack_core::warp::warp_cubic;

fn main() {
    let mut out: Option<PathBuf> = None;
    let mut files = Vec::new();
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--out" => out = Some(args.next().expect("--out needs a folder").into()),
            "-h" | "--help" => return eprintln!("usage: lineup [--out DIR] FILE.jpg FILE.jpg ..."),
            _ => files.push(PathBuf::from(a)),
        }
    }
    if files.len() < 2 {
        eprintln!("give two photos or more; the others are lined up on the first");
        std::process::exit(2);
    }
    let read = |file: &PathBuf| -> Rgb<u8> {
        let photo = std::fs::read(file).map_err(|e| e.to_string()).and_then(|b| decode_jpeg(&b));
        photo.unwrap_or_else(|e| {
            eprintln!("{}: {e}", file.display());
            std::process::exit(1);
        })
    };
    let save = |name: String, picture: &Rgb<u8>| {
        let Some(dir) = &out else { return };
        let written = std::fs::create_dir_all(dir).map_err(|e| e.to_string());
        if let Err(e) = written.and_then(|()| write_jpeg(picture, &dir.join(&name), 95, None)) {
            eprintln!("{name}: {e}");
            std::process::exit(1);
        }
    };
    let first = read(&files[0]);
    let reference = Reference::new(Guide::new(&first));
    let detail = Detail::new(&reference, &first);
    drop(first);
    let mut near = None;
    let mut report = Vec::new();
    for file in &files[1..] {
        let photo = read(file);
        let start = Instant::now();
        let guide = Guide::new(&photo);
        let prepared = start.elapsed();
        let m = reference.line_up(&guide, near.as_ref());
        let found = start.elapsed() - prepared;
        let mut lined = Rgb::new(photo.width, photo.height);
        if m.verdict != Verdict::No {
            warp_cubic(&photo, &m.transform, &mut lined);
        }
        report.push(json!({
            "file": file.display().to_string(),
            "verdict": match m.verdict { Verdict::Good => "good", Verdict::Partly => "partly", Verdict::No => "no" },
            "agree": m.agree, "alike": m.alike, "still": m.still,
            // Fine detail beside the first photo's; much less than the others means it is blurred.
            "detail": if m.verdict == Verdict::No { None } else { detail.compare(&lined, &m) },
            "moved_px": if m.verdict == Verdict::No { None } else { Some(m.movement(photo.width, photo.height)) },
            "transform": m.transform.h, "prepare_ms": prepared.as_millis() as u64, "line_up_ms": found.as_millis() as u64,
        }));
        if m.verdict == Verdict::No {
            continue;
        }
        near = Some(m.transform);
        if out.is_some() {
            let name = file.file_stem().unwrap_or_default().to_string_lossy();
            save(format!("{name}-lined-up.jpg"), &lined);
            let data = m.map.data.iter().flat_map(|&v| match v { SAME => [255; 3], DIFFERENT => [230, 40, 40], _ => [0; 3] }).collect();
            save(format!("{name}-map.jpg"), &Rgb { width: m.map.width, height: m.map.height, data });
        }
    }
    println!("{}", serde_json::to_string_pretty(&json!({ "reference": files[0].display().to_string(), "photos": report })).expect("plain values"));
}
