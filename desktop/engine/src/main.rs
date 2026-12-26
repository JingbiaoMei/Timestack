//! Timestack's engine as a program: the desktop app starts it to stack photos, as it starts ffmpeg to make
//! videos. It reads one request (JSON) from its input and answers in lines of JSON, each an event:
//!
//! - `{"do": "version"}`: `{"event": "version", "version": ...}`.
//! - `{"do": "sets", "files": [...]}`: which photos are exposures of the same view, for HDR.
//!   `{"event": "sets", "sets": [[0, 1, 2], ...]}`, numbers of `files`, in the order they were taken.
//! - `{"do": "look", "file": FILE, "out": FILE}`: a small JPEG of a photo. `{"event": "look", "orientation":
//!   1 to 8}`, the way it is to be turned (as in EXIF).
//! - `{"do": "stack", "files": [...], "mode": "hdr", "out": FILE, ...}`: see [`Order`]. A `photo` event
//!   after each photo, `preview` when there is a new one (with its `orientation`), `finishing` with how far that is, `saving`, and
//!   at last `done`.
//!
//! The last event is `failed`, with the `reason`, if something went wrong. Stopping the program part way
//! leaves no result; the app deletes its working folder.
//!
//! Photos are JPEGs, or raw files built like a TIFF (ARW, NEF, CR2, DNG, ...), with the JPEG inside
//! used for previews, stacks other than HDR and the faster HDR option.

mod raw;

use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use timestack_core::decode::decode_jpeg;
use timestack_core::metadata::{self, Shot};
use timestack_core::output::{encode_jpeg, write_jpeg, write_tiff16};
use timestack_core::stack::{Mode, Stacker, middle_exposure};

mod nightscape;

const PREVIEW_SIDE: usize = 1600;
/// The last one, and a photo looked at: sharp in a window that fills a 4K screen.
const SHARP_SIDE: usize = 4096;
const PREVIEW_EVERY: Duration = Duration::from_millis(700);
/// Enough of a photo's start to hold its details.
const START: u64 = 256 << 10;

fn main() {
    let mut request = String::new();
    let read = std::io::stdin().read_to_string(&mut request).map_err(|e| format!("reading the request: {e}"));
    let mut tell = |event: Value| {
        // The app has gone if this fails: then there is nobody to work for.
        let mut out = std::io::stdout().lock();
        if writeln!(out, "{event}").and_then(|()| out.flush()).is_err() {
            std::process::exit(1);
        }
    };
    if let Err(reason) = read.and_then(|_| answer(&request, &mut tell)) {
        tell(json!({ "event": "failed", "reason": reason }));
        std::process::exit(1);
    }
}

fn answer(request: &str, tell: &mut impl FnMut(Value)) -> Result<(), String> {
    let request: Value = serde_json::from_str(request).map_err(|e| format!("the request is not JSON: {e}"))?;
    let files = || -> Vec<PathBuf> { request["files"].as_array().into_iter().flatten().filter_map(|f| f.as_str()).map(PathBuf::from).collect() };
    match request["do"].as_str() {
        Some("version") => tell(json!({ "event": "version", "version": timestack_core::version() })),
        Some("sets") => tell(json!({ "event": "sets", "sets": sets(&files()) })),
        Some("look") => {
            let path = |k: &str| request[k].as_str().map(PathBuf::from).ok_or(format!("no {k}"));
            let file = path("file")?;
            let out = path("out")?;
            let orientation = match read(&file) {
                Ok(jpeg) => {
                    let mut one = Stacker::new(Mode::Latest);
                    one.add(&decode_jpeg(&jpeg)?)?;
                    write_jpeg(&one.preview(SHARP_SIDE).ok_or("an empty photo")?, &out, 88, metadata::photo_profile(&jpeg).as_deref())?;
                    metadata::orientation(&jpeg)
                }
                Err(reason) => {
                    let bytes = std::fs::read(file).map_err(|_| reason)?;
                    let (p, orientation) = timestack_core::raw_hdr::preview_file(&bytes, SHARP_SIDE)?;
                    write_jpeg(&p, &out, 88, None)?;
                    orientation
                }
            };
            tell(json!({ "event": "look", "orientation": orientation }));
        }
        Some("rejoin") => nightscape::run(&request, &[], tell)?,
        Some("stack") if request["mode"] == "nightscape" => nightscape::run(&request, &files(), tell)?,
        Some("stack") => stack(&Order::from(&request, files())?, tell)?,
        other => return Err(format!("unknown request {other:?}")),
    }
    Ok(())
}

/// What to stack, and how.
struct Order {
    files: Vec<PathBuf>,
    mode: Mode,
    line_up: bool,
    fast: bool,
    /// The extension selects a 16-bit TIFF, linear DNG or JPEG.
    out: PathBuf,
    quality: u8,
    /// Where to keep a small JPEG of the stack so far, for the app to show.
    preview: Option<PathBuf>,
    /// The folder for the photos a stack without passers-by keeps.
    work: Option<PathBuf>,
    /// Memory for photos being decoded or waiting (MB).
    memory_mb: usize,
    /// For the result's details: what it is, and the program's name.
    description: String,
    software: String,
}

impl Order {
    fn from(v: &Value, files: Vec<PathBuf>) -> Result<Order, String> {
        let text = |k: &str| v[k].as_str().map(str::to_string);
        let mode = Mode::from_name(&text("mode").ok_or("no mode")?, v["comet_length"].as_f64().unwrap_or(30.0) as f32)?;
        if files.is_empty() {
            return Err("there is nothing to stack".into());
        }
        Ok(Order {
            files,
            mode,
            fast: v["fast"].as_bool().unwrap_or(false),
            line_up: v["line_up"].as_bool().unwrap_or(false),
            out: text("out").ok_or("no place for the result")?.into(),
            quality: v["quality"].as_u64().unwrap_or(95).clamp(1, 100) as u8,
            preview: text("preview").map(PathBuf::from),
            work: text("work").map(PathBuf::from),
            memory_mb: v["memory_mb"].as_u64().unwrap_or(2048) as usize,
            description: text("description").unwrap_or_else(|| mode.name().into()),
            software: text("software").unwrap_or_else(|| format!("Timestack {}", timestack_core::version())),
        })
    }
}

fn shot(file: &Path) -> Shot {
    let mut start = Vec::new();
    // A photo that cannot be read is told apart later, when it is its turn.
    let _ = File::open(file).and_then(|f| f.take(START).read_to_end(&mut start));
    metadata::shot(&start)
}

/// The sets of exposures among `files`, whatever their order: each the numbers of its files.
fn sets(files: &[PathBuf]) -> Vec<Vec<usize>> {
    let shots: Vec<Shot> = files.iter().map(|f| shot(f)).collect();
    let mut order: Vec<usize> = (0..files.len()).collect();
    // By time where every photo has one, otherwise as given.
    if shots.iter().all(|s| s.taken.is_some()) {
        order.sort_by(|&a, &b| shots[a].taken.partial_cmp(&shots[b].taken).unwrap_or(std::cmp::Ordering::Equal));
    }
    let sorted: Vec<Shot> = order.iter().map(|&i| shots[i]).collect();
    metadata::exposure_sets(&sorted).into_iter().map(|r| order[r].to_vec()).collect()
}

/// The photo as a JPEG file: itself, or the one inside a raw file.
fn read(file: &Path) -> Result<Vec<u8>, String> {
    let bytes = std::fs::read(file).map_err(|e| format!("it could not be read: {e}"))?;
    if bytes.starts_with(&[0xFF, 0xD8]) {
        return Ok(bytes);
    }
    metadata::raw_jpeg(&bytes).ok_or_else(|| "it is neither a JPEG nor a raw file with a JPEG inside".into())
}

fn name(file: &Path) -> String {
    file.file_name().unwrap_or(file.as_os_str()).to_string_lossy().into_owned()
}

fn stack(order: &Order, tell: &mut impl FnMut(Value)) -> Result<(), String> {
    let started = Instant::now();
    let mut files = order.files.clone();
    if order.mode == Mode::Hdr {
        // The others are lined up on the exposure in the middle, so it goes first.
        let exposures: Vec<Option<f64>> = files.iter().map(|f| shot(f).exposure).collect();
        files[..=middle_exposure(&exposures)].rotate_right(1);
        let jpeg = files.iter().filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("jpg") || e.eq_ignore_ascii_case("jpeg"))).count();
        if !order.fast && jpeg == 0 {
            return raw::stack(order, &files, tell, started);
        }
        if !order.fast && jpeg < files.len() {
            return Err("Choose raw files or JPEGs together, or use the JPEGs inside the raw files.".into());
        }
    }
    if order.out.extension().is_some_and(|e| e.eq_ignore_ascii_case("dng")) {
        return Err("A linear DNG needs HDR from raw files.".into());
    }
    let total = files.len();
    let mut stacker = Stacker::new(order.mode);
    stacker.set_line_up(order.line_up);
    stacker.set_decode_memory(order.memory_mb << 20);
    if let Some(work) = &order.work {
        stacker.set_frame_dir(work);
    }
    let mut skipped = Vec::new();
    let mut added: Vec<String> = Vec::new();
    // The first photo added, for the result's details.
    let mut first: Vec<u8> = Vec::new();
    let mut last_preview: Option<Instant> = None;
    let mut done = 0;
    let mut preview = |s: &Stacker, orientation: u16, tell: &mut dyn FnMut(Value), last: bool| {
        let Some(path) = &order.preview else { return };
        if !last && last_preview.is_some_and(|t| t.elapsed() < PREVIEW_EVERY) {
            return;
        }
        // Written beside it and renamed, so the app never reads half a picture.
        let partial = path.with_extension("partial");
        let saved = s.preview(if last { SHARP_SIDE } else { PREVIEW_SIDE }).map(|p| write_jpeg(&p, &partial, 88, s.profile.as_deref()).is_ok() && std::fs::rename(&partial, path).is_ok());
        if saved == Some(true) {
            tell(json!({ "event": "preview", "orientation": orientation }));
        }
        last_preview = Some(Instant::now());
    };
    while done < total {
        let batch = &files[done..(done + stacker.batch_size()).min(total)];
        let mut problems: Vec<Option<String>> = Vec::with_capacity(batch.len());
        let mut readable = Vec::with_capacity(batch.len());
        for file in batch {
            match read(file) {
                Ok(jpeg) => {
                    readable.push(jpeg);
                    problems.push(None);
                }
                Err(e) => problems.push(Some(e)),
            }
        }
        let nobody = stacker.frames() == 0;
        let turned = metadata::orientation(if nobody { readable.first().unwrap_or(&first) } else { &first });
        let mut results = stacker.add_jpegs_then(&readable, |s, _| preview(s, turned, tell, false)).into_iter();
        let mut jpegs = readable.into_iter();
        for (file, problem) in batch.iter().zip(problems) {
            done += 1;
            let mut event = json!({ "event": "photo", "done": done, "total": total });
            let problem = problem.or_else(|| {
                let (jpeg, result) = (jpegs.next().unwrap_or_default(), results.next()?);
                if result.is_ok() && nobody && first.is_empty() {
                    first = jpeg;
                }
                result.err()
            });
            match problem {
                Some(reason) => {
                    let problem = json!({ "file": name(file), "reason": reason });
                    event["skipped"] = problem.clone();
                    skipped.push(problem);
                }
                None => added.push(name(file)),
            }
            tell(event);
        }
    }
    let Some((width, height)) = stacker.size() else {
        let why = skipped.first().map(|s| format!(" {}: {}", s["file"].as_str().unwrap_or(""), s["reason"].as_str().unwrap_or("")));
        return Err(format!("None of the photos could be stacked.{}", why.unwrap_or_default()));
    };
    let orientation = metadata::orientation(&first);
    loop {
        let (rows, all) = stacker.finish_step()?;
        if rows >= all {
            break;
        }
        tell(json!({ "event": "finishing", "done": rows, "total": all }));
        preview(&stacker, orientation, tell, false);
    }
    preview(&stacker, orientation, tell, true);
    tell(json!({ "event": "saving" }));
    let profile = stacker.profile.clone();
    let tiff = order.out.extension().is_some_and(|e| e.eq_ignore_ascii_case("tif") || e.eq_ignore_ascii_case("tiff"));
    let partial = order.out.with_extension("partial");
    let written = if tiff {
        stacker.result_u16().and_then(|p| write_tiff16(&p, &partial, orientation, profile.as_deref()))
    } else {
        let exif = metadata::stack_exif(&first, &format!("{}: a stack of {} photos", order.description, stacker.frames()), &order.software);
        let jpeg = stacker.result_u8().and_then(|p| encode_jpeg(&p, order.quality, profile.as_deref(), Some(&exif)));
        jpeg.and_then(|j| std::fs::write(&partial, j).map_err(|e| format!("saving the picture: {e}")))
    };
    if let Err(e) = written.and_then(|()| std::fs::rename(&partial, &order.out).map_err(|e| format!("saving the picture: {e}"))) {
        let _ = std::fs::remove_file(&partial);
        return Err(e);
    }
    tell(json!({
        "event": "done",
        "out": order.out.to_string_lossy(),
        "frames": stacker.frames(),
        "width": width,
        "height": height,
        "orientation": orientation,
        "skipped": skipped,
        // Lining up: the furthest a photo moved, in pixels.
        "moved": stacker.fitted().iter().map(|f| f.moved).fold(0.0, f32::max),
        "blurred": stacker.blurred().iter().filter_map(|&i| added.get(i)).collect::<Vec<_>>(),
        "seconds": started.elapsed().as_secs_f64(),
    }));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use timestack_core::image::Rgb;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Folder {
            let path = std::env::temp_dir().join(format!("timestack-engine-{}-{name}", std::process::id()));
            std::fs::create_dir_all(&path).unwrap();
            Folder(path)
        }

        fn photo(&self, name: &str, level: u8) -> String {
            let path = self.0.join(name);
            write_jpeg(&Rgb { width: 64, height: 48, data: vec![level; 64 * 48 * 3] }, &path, 95, None).unwrap();
            path.to_string_lossy().into_owned()
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn ask(request: Value) -> (Result<(), String>, Vec<Value>) {
        let mut events = Vec::new();
        let result = answer(&request.to_string(), &mut |e| events.push(e));
        (result, events)
    }

    #[test]
    fn every_kind_makes_a_picture() {
        let dir = Folder::new("kinds");
        let files = vec![dir.photo("a.jpg", 120), dir.photo("b.jpg", 40), dir.photo("c.jpg", 200)];
        std::fs::write(dir.0.join("d.jpg"), b"no photo").unwrap();
        let files = [files, vec![dir.0.join("d.jpg").to_string_lossy().into_owned()]].concat();
        for (mode, level) in [("lighten", 200), ("darken", 40), ("mean", 120), ("median", 120), ("hdr", 120), ("comet", 200)] {
            for ending in ["jpg", "tif"] {
                let out = dir.0.join(format!("{mode}.{ending}"));
                let preview = dir.0.join("preview.jpg");
                let (result, events) = ask(json!({ "do": "stack", "files": files, "mode": mode, "line_up": true, "out": out, "preview": preview, "work": dir.0 }));
                result.unwrap();
                let done = events.last().unwrap();
                assert_eq!((done["event"].as_str(), done["frames"].as_u64(), done["skipped"][0]["file"].as_str()), (Some("done"), Some(3), Some("d.jpg")));
                assert_eq!(events.iter().filter(|e| e["event"] == "photo").count(), 4);
                assert!(events.iter().any(|e| e["event"] == "preview") && preview.exists());
                if ending == "jpg" {
                    let back = decode_jpeg(&std::fs::read(&out).unwrap()).unwrap();
                    assert!((back.data[0] as i32 - level).abs() <= if mode == "hdr" { 30 } else { 1 }, "{mode}: {}", back.data[0]);
                }
                assert!(!out.with_extension("partial").exists());
            }
        }
    }

    #[test]
    fn mistakes_are_explained() {
        let dir = Folder::new("mistakes");
        assert!(answer("nonsense", &mut |_| {}).is_err());
        assert!(ask(json!({ "do": "dance" })).0.unwrap_err().contains("dance"));
        assert!(ask(json!({ "do": "stack", "files": [], "mode": "mean", "out": "x.jpg" })).0.unwrap_err().contains("nothing"));
        let missing = dir.0.join("missing.jpg");
        let error = ask(json!({ "do": "stack", "files": [missing], "mode": "mean", "out": dir.0.join("x.jpg") })).0.unwrap_err();
        assert!(error.contains("missing.jpg") && error.contains("read"), "{error}");
        let nowhere = json!({ "do": "stack", "files": [dir.photo("a.jpg", 9)], "mode": "mean", "out": dir.0.join("no/such/x.jpg") });
        assert!(ask(nowhere).0.unwrap_err().contains("saving"));
        let (seen, events) = ask(json!({ "do": "look", "file": dir.photo("c.jpg", 77), "out": dir.0.join("small.jpg") }));
        seen.unwrap();
        assert_eq!(events[0]["orientation"], 1);
        assert_eq!(decode_jpeg(&std::fs::read(dir.0.join("small.jpg")).unwrap()).unwrap().width, 64);
        assert!(ask(json!({ "do": "look", "file": missing, "out": "x.jpg" })).0.is_err());
        assert_eq!(ask(json!({ "do": "version" })).1[0]["version"], timestack_core::version());
        assert_eq!(ask(json!({ "do": "sets", "files": [dir.photo("b.jpg", 9)] })).1[0]["sets"], json!([]));
    }
}
