//! Raw brackets have one temporary file and a second pass after the last input.
use super::*;
use timestack_core::raw_hdr::RawHdr;

pub(super) fn stack(order: &Order, files: &[PathBuf], tell: &mut impl FnMut(Value), started: Instant) -> Result<(), String> {
    let dir = order.work.clone().unwrap_or_else(std::env::temp_dir);
    let mut hdr = RawHdr::new(&dir, order.line_up)?;
    let mut skipped = Vec::new();
    let mut added = Vec::new();
    let preview = |hdr: &RawHdr, side, tell: &mut dyn FnMut(Value)| {
        let Some(path) = &order.preview else { return };
        let partial = path.with_extension("partial");
        if let Some(p) = hdr.preview(side)
            && write_jpeg(&p, &partial, 88, None).is_ok()
            && std::fs::rename(&partial, path).is_ok()
        {
            tell(json!({ "event": "preview", "orientation": hdr.orientation() }));
        }
    };
    for (i, path) in files.iter().enumerate() {
        let mut event = json!({ "event": "photo", "done": i + 1, "total": files.len() });
        let result = std::fs::read(path).map_err(|e| format!("it could not be read: {e}")).and_then(|bytes| hdr.add(&bytes));
        if let Err(reason) = result {
            let problem = json!({ "file": name(path), "reason": reason });
            event["skipped"] = problem.clone();
            skipped.push(problem);
        } else {
            if added.is_empty() {
                preview(&hdr, PREVIEW_SIDE, tell);
            }
            added.push(name(path));
        }
        tell(event);
    }
    if added.len() < 2 {
        let why = skipped.first().and_then(|s| s["reason"].as_str()).unwrap_or("");
        return Err(format!("HDR needs at least two matching raw photos. {why}"));
    }
    let (width, height) = hdr.size().unwrap();
    let format = match order.out.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase().as_str() {
        "dng" => "dng",
        "tif" | "tiff" => "tiff",
        _ => "jpeg",
    };
    loop {
        let (done, total) = hdr.finish_step(format == "dng")?;
        if done == total {
            break;
        }
        tell(json!({ "event": "finishing", "done": done, "total": total }));
    }
    preview(&hdr, SHARP_SIDE, tell);
    tell(json!({ "event": "saving" }));
    let partial = order.out.with_extension("partial");
    let written = hdr.write(&partial, format, order.quality, &order.software);
    if let Err(e) = written.and_then(|()| std::fs::rename(&partial, &order.out).map_err(|e| format!("saving the picture: {e}"))) {
        let _ = std::fs::remove_file(&partial);
        return Err(e);
    }
    tell(json!({
        "event": "done", "out": order.out, "frames": added.len(), "width": width, "height": height,
        "orientation": hdr.orientation(), "skipped": skipped,
        "moved": hdr.fitted().iter().map(|f| f.moved).fold(0.0, f32::max),
        "blurred": hdr.blurred().iter().filter_map(|&i| added.get(i)).collect::<Vec<_>>(),
        "seconds": started.elapsed().as_secs_f64(),
    }));
    Ok(())
}
