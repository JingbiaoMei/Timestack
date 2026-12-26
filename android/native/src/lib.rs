//! The functions behind the Kotlin object `io.github.jingbiaomei.timestack.Native`.
//!
//! Results cross into Kotlin as JSON strings, so this layer stays thin. A panic in the engine is
//! caught here and returned as `{"error": ...}` instead of crashing the app.

mod raw;

use std::collections::VecDeque;
use std::ffi::{CStr, CString};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::Mutex;

use jni_sys::{JNIEnv, jboolean, jdouble, jfloat, jint, jintArray, jlong, jobject, jstring};
use timestack_core::bench;
use timestack_core::output::{write_jpeg, write_tiff16};
use timestack_core::metadata;
use timestack_core::stack::{Mode, Stacker, middle_exposure};
use timestack_core::video::{FrameMaker, Levels, Yuv420, video_size};
use rayon::prelude::*;
use serde_json::json;

mod nightscape;

static HEAT: Mutex<Option<bench::Heat>> = Mutex::new(None);

/// JSON with every non-ASCII character escaped, so it survives JNI's "modified UTF-8".
fn ascii(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        if ch.is_ascii() {
            out.push(ch);
        } else {
            let mut units = [0u16; 2];
            for u in ch.encode_utf16(&mut units) {
                out.push_str(&format!("\\u{u:04x}"));
            }
        }
    }
    out
}

fn guarded(f: impl FnOnce() -> String) -> String {
    catch_unwind(AssertUnwindSafe(f)).unwrap_or_else(|panic| {
        let msg = panic
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| panic.downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "unknown".into());
        json!({ "error": format!("engine crashed: {msg}") }).to_string()
    })
}

/// # Safety
/// `env` must be the JNIEnv of the calling thread.
unsafe fn to_jstring(env: *mut JNIEnv, s: &str) -> jstring {
    let c = CString::new(ascii(s)).unwrap_or_default();
    // SAFETY: valid env per the caller; `c` is NUL-terminated and outlives the call.
    unsafe { ((**env).v1_1.NewStringUTF)(env, c.as_ptr()) }
}

/// # Safety
/// `env` must be the JNIEnv of the calling thread and `s` a live Java string or null.
unsafe fn from_jstring(env: *mut JNIEnv, s: jstring) -> String {
    if s.is_null() {
        return String::new();
    }
    // SAFETY: as above; the chars are released before returning.
    unsafe {
        let p = ((**env).v1_1.GetStringUTFChars)(env, s, std::ptr::null_mut());
        if p.is_null() {
            return String::new();
        }
        let out = CStr::from_ptr(p).to_string_lossy().into_owned();
        ((**env).v1_1.ReleaseStringUTFChars)(env, s, p);
        out
    }
}

/// # Safety
/// `env` must be the JNIEnv of the calling thread and `array` a live Java int array.
unsafe fn ints(env: *mut JNIEnv, array: jintArray) -> Vec<jint> {
    // SAFETY: per the contract above; the region is the whole array.
    unsafe {
        let n = ((**env).v1_1.GetArrayLength)(env, array).max(0);
        let mut buf = vec![0 as jint; n as usize];
        ((**env).v1_1.GetIntArrayRegion)(env, array, 0, n, buf.as_mut_ptr());
        buf
    }
}

/// # Safety
/// Called by the JVM.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_io_github_jingbiaomei_timestack_Native_version(env: *mut JNIEnv, _this: jobject) -> jstring {
    unsafe { to_jstring(env, timestack_core::version()) }
}

/// # Safety
/// Called by the JVM.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_io_github_jingbiaomei_timestack_Native_threads(_env: *mut JNIEnv, _this: jobject) -> jint {
    timestack_core::threads() as jint
}

/// # Safety
/// Called by the JVM.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_io_github_jingbiaomei_timestack_Native_benchCompute(env: *mut JNIEnv, _this: jobject) -> jstring {
    let s = guarded(|| bench::bench_compute().to_string());
    unsafe { to_jstring(env, &s) }
}

/// # Safety
/// Called by the JVM.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_io_github_jingbiaomei_timestack_Native_benchStorage(
    env: *mut JNIEnv,
    _this: jobject,
    dir: jstring,
    mb: jint,
) -> jstring {
    let dir = unsafe { from_jstring(env, dir) };
    let s = guarded(|| match bench::bench_storage(Path::new(&dir), mb.max(8) as usize) {
        Ok(v) => v.to_string(),
        Err(e) => json!({ "error": e }).to_string(),
    });
    unsafe { to_jstring(env, &s) }
}

/// Reads the whole file behind `fd`, then times decoding it. Takes ownership of `fd` and closes it.
///
/// # Safety
/// Called by the JVM with a descriptor detached from its ParcelFileDescriptor.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_io_github_jingbiaomei_timestack_Native_benchFile(env: *mut JNIEnv, _this: jobject, fd: jint) -> jstring {
    let s = guarded(|| {
        if fd < 0 {
            return json!({ "error": "no file descriptor" }).to_string();
        }
        // SAFETY: the app detached `fd` for us, so we are its only owner.
        match unsafe { read_fd(fd, u64::MAX) } {
            Ok(bytes) => bench::bench_file(&bytes).to_string(),
            Err(e) => json!({ "error": format!("reading the file: {e}") }).to_string(),
        }
    });
    unsafe { to_jstring(env, &s) }
}

/// Reads everything from `fd`, or its first `most` bytes, then closes it.
///
/// # Safety
/// `fd` must be an open descriptor that nothing else owns.
#[cfg(unix)]
unsafe fn read_fd(fd: jint, most: u64) -> std::io::Result<Vec<u8>> {
    use std::io::Read;
    use std::os::fd::FromRawFd;
    // SAFETY: per the contract above.
    let mut file = unsafe { std::fs::File::from_raw_fd(fd) }.take(most);
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// The bridge only runs on Android; elsewhere it builds for its tests.
///
/// # Safety
/// Nothing to uphold.
#[cfg(not(unix))]
unsafe fn read_fd(_fd: jint, _most: u64) -> std::io::Result<Vec<u8>> {
    Err(std::io::Error::other("file descriptors are read on Android only"))
}

/// # Safety
/// Called by the JVM.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_io_github_jingbiaomei_timestack_Native_heatStart(_env: *mut JNIEnv, _this: jobject) {
    let heat = catch_unwind(bench::Heat::new).ok();
    *HEAT.lock().unwrap_or_else(|e| e.into_inner()) = heat;
}

/// One heat-test step; returns its time in milliseconds, or -1 if the test was not started.
///
/// # Safety
/// Called by the JVM.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_io_github_jingbiaomei_timestack_Native_heatStep(_env: *mut JNIEnv, _this: jobject) -> jdouble {
    let mut guard = HEAT.lock().unwrap_or_else(|e| e.into_inner());
    match guard.as_mut() {
        Some(heat) => catch_unwind(AssertUnwindSafe(|| heat.step())).unwrap_or(-1.0),
        None => -1.0,
    }
}

/// # Safety
/// Called by the JVM.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_io_github_jingbiaomei_timestack_Native_heatStop(_env: *mut JNIEnv, _this: jobject) {
    *HEAT.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

// --- Stacking ---------------------------------------------------------------------------------
//
// A stack lives on the Rust side. Kotlin holds it as a handle (a pointer to a boxed Job), uses it
// from one thread at a time, and frees it with stackFree.

/// A stack and, while a video is being made, its frames waiting for the phone's video encoder.
struct Job {
    raw: Option<raw::Bracket>,
    stacker: Stacker,
    video: Option<Video>,
}

struct Video {
    maker: FrameMaker,
    /// Frames of the photos as they are, not of the stack: a plain time lapse beside the stack.
    plain: bool,
    waiting: VecDeque<Yuv420>,
    /// The frame given to the encoder last, to give again (to hold the end of the video).
    last: Option<Yuv420>,
}

impl Video {
    fn push(&mut self, s: &impl Levels) {
        if let Some(frame) = self.maker.frame(s) {
            self.waiting.push_back(frame);
        }
    }
}

/// # Safety
/// `handle` must be 0 or come from stackNew/stackLoad and not have been freed.
unsafe fn job<'a>(handle: jlong) -> Option<&'a mut Job> {
    // SAFETY: per the contract above.
    (handle != 0).then(|| unsafe { &mut *(handle as *mut Job) })
}

/// # Safety
/// As for [`job`].
unsafe fn stacker<'a>(handle: jlong) -> Option<&'a mut Stacker> {
    unsafe { job(handle) }.map(|j| &mut j.stacker)
}

fn into_handle(stacker: Stacker) -> jlong {
    Box::into_raw(Box::new(Job { stacker, video: None, raw: None })) as jlong
}

fn info(s: &Stacker) -> serde_json::Value {
    let (width, height) = s.size().unwrap_or((0, 0));
    json!({
        "mode": s.mode().name(),
        "frames": s.frames(),
        "width": width,
        "height": height,
        "batch": s.batch_size(),
        "blurred": s.blurred(),
        "note": s.note,
    })
}

/// A new, empty stack; 0 if `mode` is unknown. `line_up` moves each photo to fit the first one, for the
/// kinds that can. A stack that removes passers-by (median) keeps its photos in `frame_dir`.
///
/// # Safety
/// Called by the JVM.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_io_github_jingbiaomei_timestack_Native_stackNew(
    env: *mut JNIEnv,
    _this: jobject,
    mode: jstring,
    comet_length: jfloat,
    line_up: jboolean,
    frame_dir: jstring,
) -> jlong {
    let mode = unsafe { from_jstring(env, mode) };
    let frame_dir = unsafe { from_jstring(env, frame_dir) };
    if mode == "raw-hdr" || mode == "raw-dng" {
        let Ok(hdr) = timestack_core::raw_hdr::RawHdr::new(Path::new(&frame_dir), line_up) else { return 0 };
        let raw = Some(raw::Bracket { hdr, linear: mode == "raw-dng" });
        return Box::into_raw(Box::new(Job { stacker: Stacker::new(Mode::Hdr), video: None, raw })) as jlong;
    }
    Mode::from_name(&mode, comet_length)
        .map(|m| {
            let mut stacker = Stacker::new(m);
            stacker.set_line_up(line_up);
            if !frame_dir.is_empty() {
                stacker.set_frame_dir(Path::new(&frame_dir));
            }
            into_handle(stacker)
        })
        .unwrap_or(0)
}

/// Which of these JPEGs (descriptors, taken over and closed) is the exposure in the middle, which an HDR
/// stack starts from; the first if any does not say how it was exposed.
///
/// # Safety
/// Called by the JVM with descriptors detached from their ParcelFileDescriptors (-1 for none).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_io_github_jingbiaomei_timestack_Native_middleExposure(env: *mut JNIEnv, _this: jobject, fds: jintArray) -> jint {
    // SAFETY: the JVM gives a live array.
    let fds = unsafe { ints(env, fds) };
    let exposures: Vec<Option<f64>> = fds
        .into_iter()
        // SAFETY: the app detached each descriptor for us, so we are its only owner.
        .map(|fd| (fd >= 0).then(|| unsafe { read_fd(fd, 256 << 10) }.ok()).flatten().and_then(|start| metadata::exposure(&start)))
        .collect();
    middle_exposure(&exposures) as jint
}

/// A stack saved with stackSave; 0 if the file cannot be loaded.
///
/// # Safety
/// Called by the JVM.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_io_github_jingbiaomei_timestack_Native_stackLoad(env: *mut JNIEnv, _this: jobject, path: jstring) -> jlong {
    let path = unsafe { from_jstring(env, path) };
    catch_unwind(|| Stacker::load(Path::new(&path))).ok().and_then(|r| r.ok()).map(into_handle).unwrap_or(0)
}

/// Sets the memory decoded photos may use while they wait to be added; more lets more cores decode at
/// once.
///
/// # Safety
/// Called by the JVM with a live handle.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_io_github_jingbiaomei_timestack_Native_stackSetDecodeMemory(
    _env: *mut JNIEnv,
    _this: jobject,
    handle: jlong,
    bytes: jlong,
) {
    if let Some(st) = unsafe { stacker(handle) } {
        st.set_decode_memory(bytes.max(0) as usize);
    }
}

/// # Safety
/// Called by the JVM with a live handle.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_io_github_jingbiaomei_timestack_Native_stackInfo(env: *mut JNIEnv, _this: jobject, handle: jlong) -> jstring {
    let s = match unsafe { job(handle) } {
        Some(j) => j.raw.as_ref().map_or_else(|| info(&j.stacker), raw::Bracket::info).to_string(),
        None => json!({ "error": "no stack" }).to_string(),
    };
    unsafe { to_jstring(env, &s) }
}

/// Adds JPEG files in order. Takes ownership of every descriptor in `fds` and closes them. Returns
/// `{"errors": [null or message, one per file], ...stackInfo}`; a file with an error was skipped.
///
/// # Safety
/// Called by the JVM with a live handle and descriptors detached from their ParcelFileDescriptors.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_io_github_jingbiaomei_timestack_Native_stackAdd(
    env: *mut JNIEnv,
    _this: jobject,
    handle: jlong,
    fds: jintArray,
) -> jstring {
    // SAFETY: valid env and array from the JVM.
    let fds = unsafe { ints(env, fds) };
    let job = unsafe { job(handle) };
    let s = guarded(move || {
        // Read every file first, so each descriptor is closed even if there is no stack.
        let files: Vec<Result<Vec<u8>, String>> = fds
            .into_par_iter()
            .map(|fd| {
                if fd < 0 {
                    return Err("no file descriptor".to_string());
                }
                // SAFETY: the app detached each descriptor for us, so we are its only owner.
                unsafe { read_fd(fd, u64::MAX) }.map_err(|e| format!("reading the file: {e}"))
            })
            .collect();
        let Some(Job { stacker: st, video, raw }) = job else {
            return json!({ "error": "no stack" }).to_string();
        };
        if let Some(raw) = raw {
            return raw.add(files);
        }
        let mut readable = Vec::new();
        let mut read_errors = Vec::new();
        for f in files {
            match f {
                Ok(bytes) => {
                    readable.push(bytes);
                    read_errors.push(None);
                }
                Err(e) => read_errors.push(Some(e)),
            }
        }
        let mut added = st
            .add_jpegs_then(&readable, |s, photo| {
                if let Some(v) = video.as_mut() {
                    if v.plain { v.push(photo) } else { v.push(s) }
                }
            })
            .into_iter();
        drop(readable);
        let errors: Vec<Option<String>> = read_errors
            .into_iter()
            .map(|e| match e {
                None => added.next().and_then(|r| r.err()),
                Some(e) => Some(e),
            })
            .collect();
        let mut out = info(st);
        out["errors"] = json!(errors);
        out.to_string()
    });
    unsafe { to_jstring(env, &s) }
}

/// Finishes the next strip of a stack that removes passers-by: `{"done", "total"}` in rows, equal
/// once it is finished (at once for other stacks), or `{"error"}`.
///
/// # Safety
/// Called by the JVM with a live handle.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_io_github_jingbiaomei_timestack_Native_stackFinishStep(env: *mut JNIEnv, _this: jobject, handle: jlong) -> jstring {
    let job = unsafe { job(handle) };
    let s = guarded(move || match job.map(|j| match &mut j.raw {
        Some(raw) => raw.hdr.finish_step(raw.linear),
        None => j.stacker.finish_step(),
    }) {
        Some(Ok((done, total))) => json!({ "done": done, "total": total }).to_string(),
        Some(Err(e)) => json!({ "error": e }).to_string(),
        None => json!({ "error": "no stack" }).to_string(),
    });
    unsafe { to_jstring(env, &s) }
}

/// Saves a small JPEG of the stack so far, at most `max_side` pixels on its longer side.
///
/// # Safety
/// Called by the JVM with a live handle.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_io_github_jingbiaomei_timestack_Native_stackPreview(
    env: *mut JNIEnv,
    _this: jobject,
    handle: jlong,
    path: jstring,
    max_side: jint,
) -> jstring {
    let path = unsafe { from_jstring(env, path) };
    let job = unsafe { job(handle) };
    let s = guarded(move || {
        let side = max_side.max(16) as usize;
        let Some((img, profile)) = job.and_then(|j| match &j.raw {
            Some(raw) => Some((raw.hdr.preview(side)?, None)),
            None => Some((j.stacker.preview(side)?, j.stacker.profile.as_deref())),
        }) else {
            return json!({ "error": "nothing stacked yet" }).to_string();
        };
        match write_jpeg(&img, Path::new(&path), 88, profile) {
            Ok(()) => json!({ "width": img.width, "height": img.height }).to_string(),
            Err(e) => json!({ "error": e }).to_string(),
        }
    });
    unsafe { to_jstring(env, &s) }
}

/// Saves the stack so far with `note` (JSON, returned by stackInfo after stackLoad), to carry on later.
///
/// # Safety
/// Called by the JVM with a live handle.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_io_github_jingbiaomei_timestack_Native_stackSave(
    env: *mut JNIEnv,
    _this: jobject,
    handle: jlong,
    path: jstring,
    note: jstring,
) -> jstring {
    let path = unsafe { from_jstring(env, path) };
    let note = unsafe { from_jstring(env, note) };
    let st = unsafe { stacker(handle) };
    let s = guarded(move || {
        let Some(st) = st else {
            return json!({ "error": "no stack" }).to_string();
        };
        st.note = serde_json::from_str(&note).unwrap_or(serde_json::Value::Null);
        match st.save(Path::new(&path)) {
            Ok(()) => json!({ "ok": true }).to_string(),
            Err(e) => json!({ "error": e }).to_string(),
        }
    });
    unsafe { to_jstring(env, &s) }
}

/// Saves the result as `format` "jpeg" (8-bit, at `quality`) or "tiff" (16-bit, marked with the photos'
/// EXIF `orientation`; a JPEG gets its EXIF from the app).
///
/// # Safety
/// Called by the JVM with a live handle.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_io_github_jingbiaomei_timestack_Native_stackWrite(
    env: *mut JNIEnv,
    _this: jobject,
    handle: jlong,
    path: jstring,
    format: jstring,
    quality: jint,
    orientation: jint,
) -> jstring {
    let path = unsafe { from_jstring(env, path) };
    let format = unsafe { from_jstring(env, format) };
    let job = unsafe { job(handle) };
    let s = guarded(move || {
        let Some(Job { stacker: st, raw, .. }) = job else {
            return json!({ "error": "no stack" }).to_string();
        };
        let start = std::time::Instant::now();
        let written = if let Some(raw) = raw {
            raw.hdr.write(Path::new(&path), &format, quality.clamp(1, 100) as u8, &format!("Timestack {}", timestack_core::version()))
        } else {
            match format.as_str() {
                "jpeg" => st.result_u8().and_then(|img| write_jpeg(&img, Path::new(&path), quality.clamp(1, 100) as u8, st.profile.as_deref())),
                "tiff" => st.result_u16().and_then(|img| write_tiff16(&img, Path::new(&path), orientation.clamp(1, 8) as u16, st.profile.as_deref())),
                other => Err(format!("unknown format {other:?}")),
            }
        };
        match written {
            Ok(()) => json!({ "ms": start.elapsed().as_secs_f64() * 1000.0 }).to_string(),
            Err(e) => json!({ "error": e }).to_string(),
        }
    });
    unsafe { to_jstring(env, &s) }
}

/// # Safety
/// Called by the JVM with a handle from stackNew/stackLoad, once.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_io_github_jingbiaomei_timestack_Native_stackFree(_env: *mut JNIEnv, _this: jobject, handle: jlong) {
    if handle != 0 {
        // SAFETY: the handle came from Box::into_raw and is freed only here.
        drop(unsafe { Box::from_raw(handle as *mut Job) });
    }
}

// --- Video -------------------------------------------------------------------------------------
//
// Once the first photo is in, Kotlin asks for the video size (videoSize), sets up its encoder and
// calls stackVideoStart. From then on every photo stackAdd adds leaves a frame waiting, and Kotlin
// hands each to the encoder with stackVideoNext, straight into the encoder's own buffers.

/// The video size for photos of `width` x `height`: `{"width", "height"}`, or an error if they are too
/// small. `short_side` is 2160 for 4K or 1080 for HD; see `video_size` in the engine.
///
/// # Safety
/// Called by the JVM.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_io_github_jingbiaomei_timestack_Native_videoSize(
    env: *mut JNIEnv,
    _this: jobject,
    width: jint,
    height: jint,
    short_side: jint,
) -> jstring {
    let s = match video_size(width.max(0) as usize, height.max(0) as usize, short_side.max(0) as usize) {
        Some((w, h)) => json!({ "width": w, "height": h }),
        None => json!({ "error": format!("{width}x{height} photos are too small for a video") }),
    };
    unsafe { to_jstring(env, &s.to_string()) }
}

/// Starts making a `width` x `height` video of the stack growing, or if `plain`, of the photos as they
/// are: the stack so far becomes the first frame, and each photo added after it another. The app starts
/// the video after the first photo, when the stack is that photo. Starting again replaces any frames
/// still waiting.
///
/// # Safety
/// Called by the JVM with a live handle.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_io_github_jingbiaomei_timestack_Native_stackVideoStart(
    env: *mut JNIEnv,
    _this: jobject,
    handle: jlong,
    width: jint,
    height: jint,
    plain: jboolean,
) -> jstring {
    let job = unsafe { job(handle) };
    let s = guarded(move || {
        let Some(job) = job else {
            return json!({ "error": "no stack" }).to_string();
        };
        let Some((w, h)) = job.stacker.size() else {
            return json!({ "error": "nothing stacked yet" }).to_string();
        };
        match FrameMaker::new(w, h, width.max(0) as usize, height.max(0) as usize) {
            Ok(maker) => {
                let maker = maker.with_profile(job.stacker.profile.as_deref());
                let mut video = Video { maker, plain, waiting: VecDeque::new(), last: None };
                video.push(&job.stacker);
                job.video = Some(video);
                json!({ "waiting": 1 }).to_string()
            }
            Err(e) => json!({ "error": e }).to_string(),
        }
    });
    unsafe { to_jstring(env, &s) }
}

/// Video frames waiting for stackVideoNext.
///
/// # Safety
/// Called by the JVM with a live handle.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_io_github_jingbiaomei_timestack_Native_stackVideoWaiting(_env: *mut JNIEnv, _this: jobject, handle: jlong) -> jint {
    unsafe { job(handle) }.and_then(|j| j.video.as_ref()).map_or(0, |v| v.waiting.len() as jint)
}

/// One plane of an encoder's input image: a direct buffer and how far apart its rows and pixels are.
struct Plane {
    ptr: *mut u8,
    len: usize,
    row: usize,
    pixel: usize,
}

impl Plane {
    /// # Safety
    /// `env` must be the JNIEnv of the calling thread and `buffer` a live direct ByteBuffer.
    unsafe fn new(env: *mut JNIEnv, buffer: jobject, row: jint, pixel: jint) -> Result<Plane, String> {
        // SAFETY: per the contract above.
        let (ptr, len) = unsafe {
            (((**env).v1_4.GetDirectBufferAddress)(env, buffer) as *mut u8, ((**env).v1_4.GetDirectBufferCapacity)(env, buffer))
        };
        if ptr.is_null() || len <= 0 || row <= 0 || pixel <= 0 {
            return Err("the video encoder's image is not a direct buffer".into());
        }
        Ok(Plane { ptr, len: len as usize, row: row as usize, pixel: pixel as usize })
    }

    /// Writes `w` x `h` samples, row by row, from `src`. The U and V planes of an encoder image may
    /// interleave in the same memory, so this writes through the raw pointer and never makes a slice.
    fn write(&self, src: &[u8], w: usize, h: usize) -> Result<(), String> {
        if w == 0 || h == 0 || src.len() < w * h || (h - 1) * self.row + (w - 1) * self.pixel >= self.len || self.row < (w - 1) * self.pixel + 1 {
            return Err(format!("a {w}x{h} frame does not fit the video encoder's image"));
        }
        for (y, line) in src.chunks_exact(w).take(h).enumerate() {
            // SAFETY: every offset written is below `len` (checked above), inside the buffer.
            unsafe {
                let row = self.ptr.add(y * self.row);
                if self.pixel == 1 {
                    std::ptr::copy_nonoverlapping(line.as_ptr(), row, w);
                } else {
                    for (x, &v) in line.iter().enumerate() {
                        *row.add(x * self.pixel) = v;
                    }
                }
            }
        }
        Ok(())
    }
}

/// Writes the next waiting video frame into an encoder input image (YUV 4:2:0 planes as direct
/// buffers, with their row and pixel strides), or the last frame again if `again`. Returns null when
/// written, otherwise why not.
///
/// # Safety
/// Called by the JVM with a live handle and the planes of an image the caller holds.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "system" fn Java_io_github_jingbiaomei_timestack_Native_stackVideoNext(
    env: *mut JNIEnv,
    _this: jobject,
    handle: jlong,
    y: jobject,
    y_row: jint,
    y_pixel: jint,
    u: jobject,
    v: jobject,
    uv_row: jint,
    uv_pixel: jint,
    again: jboolean,
) -> jstring {
    let planes = unsafe { (Plane::new(env, y, y_row, y_pixel), Plane::new(env, u, uv_row, uv_pixel), Plane::new(env, v, uv_row, uv_pixel)) };
    let job = unsafe { job(handle) };
    let result = catch_unwind(AssertUnwindSafe(move || -> Result<(), String> {
        let video = job.and_then(|j| j.video.as_mut()).ok_or("no video started")?;
        if !again {
            let next = video.waiting.pop_front().ok_or("no video frame waiting")?;
            video.last = Some(next);
        }
        let frame = video.last.as_ref().ok_or("no video frame yet")?;
        let (y, u, v) = (planes.0?, planes.1?, planes.2?);
        let (w, h) = (frame.width, frame.height);
        y.write(&frame.y, w, h)?;
        u.write(&frame.u, w / 2, h / 2)?;
        v.write(&frame.v, w / 2, h / 2)
    }))
    .unwrap_or_else(|_| Err("engine crashed making a video frame".into()));
    match result {
        Ok(()) => std::ptr::null_mut(),
        Err(e) => unsafe { to_jstring(env, &e) },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn non_ascii_is_escaped() {
        assert_eq!(ascii("{\"f\":\"Sunset \u{fc} \u{1f319}\"}"), concat!(r#"{"f":"Sunset "#, "\\u00fc ", "\\ud83c", "\\udf19", r#""}"#));
        let parsed: serde_json::Value = serde_json::from_str(&ascii(r#"{"f":"ü🌙"}"#)).unwrap();
        assert_eq!(parsed["f"], "ü🌙");
    }

    #[test]
    fn frames_fit_interleaved_encoder_images() {
        // NV12, as most encoders take it: a 4x2 Y plane with rows 6 apart, then U and V interleaved.
        let mut y = vec![0u8; 6 + 4];
        let mut uv = vec![0u8; 4];
        let plane = |buf: &mut Vec<u8>, offset: usize, row: usize, pixel: usize| Plane {
            // SAFETY: tests only; offset is inside the buffer.
            ptr: unsafe { buf.as_mut_ptr().add(offset) },
            len: buf.len() - offset,
            row,
            pixel,
        };
        plane(&mut y, 0, 6, 1).write(&[1, 2, 3, 4, 5, 6, 7, 8], 4, 2).unwrap();
        assert_eq!(y, [1, 2, 3, 4, 0, 0, 5, 6, 7, 8]);
        let (u, v) = (plane(&mut uv, 0, 4, 2), plane(&mut uv, 1, 4, 2));
        u.write(&[10, 11], 2, 1).unwrap();
        v.write(&[20, 21], 2, 1).unwrap();
        assert_eq!(uv, [10, 20, 11, 21]);
        // Too small an image is refused, not overrun.
        assert!(plane(&mut uv, 1, 4, 2).write(&[1, 2, 3], 3, 1).is_err());
        assert!(plane(&mut y, 0, 3, 1).write(&[0; 8], 4, 2).is_err());
    }

    #[test]
    fn panics_become_errors() {
        let s = guarded(|| panic!("boom"));
        assert!(s.contains("engine crashed: boom"));
    }
}
