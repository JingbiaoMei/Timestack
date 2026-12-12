//! The step 0 timings on a desktop, for comparison with the phone.
//!
//!     cargo run --release --example bench -- [--heat SECONDS] [--storage-mb MB] [FILE ...]
//!
//! Prints one JSON report to stdout; progress goes to stderr.

use std::path::Path;
use std::time::Instant;

use nightstack_core::bench;
use serde_json::json;

fn main() {
    let mut heat_s = 0u64;
    let mut storage_mb = 1024usize;
    let mut files = Vec::new();
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--heat" => heat_s = args.next().and_then(|v| v.parse().ok()).expect("--heat SECONDS"),
            "--storage-mb" => storage_mb = args.next().and_then(|v| v.parse().ok()).expect("--storage-mb MB"),
            "-h" | "--help" => {
                eprintln!("usage: bench [--heat SECONDS] [--storage-mb MB] [FILE ...]");
                return;
            }
            _ => files.push(a),
        }
    }

    eprintln!("compute...");
    let mut report = json!({
        "core_version": nightstack_core::version(),
        "compute": bench::bench_compute(),
    });
    eprintln!("storage...");
    report["storage"] = bench::bench_storage(&std::env::temp_dir(), storage_mb).unwrap_or_else(|e| json!({ "error": e }));

    let mut results = Vec::new();
    for f in &files {
        let name = Path::new(f).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        eprintln!("{name}...");
        let mut v = match std::fs::read(f) {
            Ok(bytes) => bench::bench_file(&bytes),
            Err(e) => json!({ "error": e.to_string() }),
        };
        v["file"] = json!(name);
        results.push(v);
    }
    report["files"] = json!(results);

    if heat_s > 0 {
        eprintln!("heat test for {heat_s} s...");
        let mut heat = bench::Heat::new();
        let start = Instant::now();
        let mut windows = Vec::new();
        let mut window = Vec::new();
        let mut window_start = 0.0;
        while start.elapsed().as_secs() < heat_s {
            window.push(heat.step());
            let now = start.elapsed().as_secs_f64();
            if now - window_start >= 10.0 {
                let avg = window.iter().sum::<f64>() / window.len() as f64;
                windows.push(json!({ "t_s": now.round(), "step_ms": (avg * 10.0).round() / 10.0 }));
                window.clear();
                window_start = now;
            }
        }
        report["heat"] = json!({ "seconds": heat_s, "windows": windows });
    }
    println!("{}", serde_json::to_string_pretty(&report).expect("JSON"));
}
