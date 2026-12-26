use super::*;
use timestack_core::nightscape::{make, save, Progress};

pub(super) fn run(request: &Value, files: &[PathBuf], tell: &mut impl FnMut(Value)) -> Result<(), String> {
    let started = Instant::now();
    let path = |key: &str| request[key].as_str().map(Path::new).ok_or_else(|| format!("no {key}"));
    let dir = path("work")?;
    let out = path("out")?;
    let preview = path("preview").ok();
    let quality = request["quality"].as_u64().unwrap_or(95).clamp(1, 100) as u8;
    if request["do"] == "rejoin" {
        let strokes = request["strokes"].as_array().ok_or("missing brush strokes")?;
        save(dir, strokes, out, preview, quality)?;
        tell(json!({"event": "done", "seconds": started.elapsed().as_secs_f64()}));
        return Ok(());
    }
    let mut result = make(files, dir, |p| {
        match p {
            Progress::Reading(0, _) => (),
            Progress::Reading(i, n) => tell(json!({"event": "photo", "done": i, "total": n})),
            Progress::Stacking(i, n) => tell(json!({"event": "finishing", "done": i, "total": n})),
            Progress::Saving => tell(json!({"event": "saving"})),
        }
        true
    })?;
    save(dir, &[], out, preview, quality)?;
    if preview.is_some() {
        tell(json!({"event": "preview", "orientation": 1}));
    }
    result["event"] = json!("done");
    result["out"] = json!(out);
    result["seconds"] = json!(started.elapsed().as_secs_f64());
    result["skipped"] = json!([]);
    result["blurred"] = json!([]);
    tell(result);
    Ok(())
}
