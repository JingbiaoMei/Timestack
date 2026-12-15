//! The functions behind the Kotlin object `io.github.jingbiaomei.nightstack.Native`.
//!
//! Results cross into Kotlin as JSON strings, so this layer stays thin. A panic in the engine is
//! caught here and returned as `{"error": ...}` instead of crashing the app.

use std::ffi::{CStr, CString};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::Mutex;

use jni_sys::{JNIEnv, jdouble, jfloat, jint, jintArray, jlong, jobject, jstring};
use nightstack_core::bench;
use nightstack_core::output::{write_jpeg, write_tiff16};
use nightstack_core::stack::{Mode, Stacker};
use rayon::prelude::*;
use serde_json::json;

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
/// Called by the JVM.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_io_github_jingbiaomei_nightstack_Native_version(env: *mut JNIEnv, _this: jobject) -> jstring {
    unsafe { to_jstring(env, nightstack_core::version()) }
}

/// # Safety
/// Called by the JVM.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_io_github_jingbiaomei_nightstack_Native_threads(_env: *mut JNIEnv, _this: jobject) -> jint {
    nightstack_core::threads() as jint
}

/// # Safety
/// Called by the JVM.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_io_github_jingbiaomei_nightstack_Native_benchCompute(env: *mut JNIEnv, _this: jobject) -> jstring {
    let s = guarded(|| bench::bench_compute().to_string());
    unsafe { to_jstring(env, &s) }
}

/// # Safety
/// Called by the JVM.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_io_github_jingbiaomei_nightstack_Native_benchStorage(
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
pub unsafe extern "system" fn Java_io_github_jingbiaomei_nightstack_Native_benchFile(env: *mut JNIEnv, _this: jobject, fd: jint) -> jstring {
    let s = guarded(|| {
        if fd < 0 {
            return json!({ "error": "no file descriptor" }).to_string();
        }
        // SAFETY: the app detached `fd` for us, so we are its only owner.
        match unsafe { read_fd(fd) } {
            Ok(bytes) => bench::bench_file(&bytes).to_string(),
            Err(e) => json!({ "error": format!("reading the file: {e}") }).to_string(),
        }
    });
    unsafe { to_jstring(env, &s) }
}

/// Reads everything from `fd`, then closes it.
///
/// # Safety
/// `fd` must be an open descriptor that nothing else owns.
#[cfg(unix)]
unsafe fn read_fd(fd: jint) -> std::io::Result<Vec<u8>> {
    use std::io::Read;
    use std::os::fd::FromRawFd;
    // SAFETY: per the contract above.
    let mut file = unsafe { std::fs::File::from_raw_fd(fd) };
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// The bridge only runs on Android; elsewhere it builds for its tests.
///
/// # Safety
/// Nothing to uphold.
#[cfg(not(unix))]
unsafe fn read_fd(_fd: jint) -> std::io::Result<Vec<u8>> {
    Err(std::io::Error::other("file descriptors are read on Android only"))
}

/// # Safety
/// Called by the JVM.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_io_github_jingbiaomei_nightstack_Native_heatStart(_env: *mut JNIEnv, _this: jobject) {
    let heat = catch_unwind(bench::Heat::new).ok();
    *HEAT.lock().unwrap_or_else(|e| e.into_inner()) = heat;
}

/// One heat-test step; returns its time in milliseconds, or -1 if the test was not started.
///
/// # Safety
/// Called by the JVM.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_io_github_jingbiaomei_nightstack_Native_heatStep(_env: *mut JNIEnv, _this: jobject) -> jdouble {
    let mut guard = HEAT.lock().unwrap_or_else(|e| e.into_inner());
    match guard.as_mut() {
        Some(heat) => catch_unwind(AssertUnwindSafe(|| heat.step())).unwrap_or(-1.0),
        None => -1.0,
    }
}

/// # Safety
/// Called by the JVM.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_io_github_jingbiaomei_nightstack_Native_heatStop(_env: *mut JNIEnv, _this: jobject) {
    *HEAT.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

// --- Stacking ---------------------------------------------------------------------------------
//
// A stack lives on the Rust side. Kotlin holds it as a handle (a pointer to a boxed Stacker), uses
// it from one thread at a time, and frees it with stackFree.

/// # Safety
/// `handle` must be 0 or come from stackNew/stackLoad and not have been freed.
unsafe fn stacker<'a>(handle: jlong) -> Option<&'a mut Stacker> {
    // SAFETY: per the contract above.
    (handle != 0).then(|| unsafe { &mut *(handle as *mut Stacker) })
}

fn into_handle(stacker: Stacker) -> jlong {
    Box::into_raw(Box::new(stacker)) as jlong
}

fn info(s: &Stacker) -> serde_json::Value {
    let (width, height) = s.size().unwrap_or((0, 0));
    json!({
        "mode": s.mode().name(),
        "frames": s.frames(),
        "width": width,
        "height": height,
        "batch": s.batch_size(),
        "note": s.note,
    })
}

/// A new, empty stack; 0 if `mode` is not lighten, comet or mean.
///
/// # Safety
/// Called by the JVM.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_io_github_jingbiaomei_nightstack_Native_stackNew(
    env: *mut JNIEnv,
    _this: jobject,
    mode: jstring,
    comet_length: jfloat,
) -> jlong {
    let mode = unsafe { from_jstring(env, mode) };
    Mode::from_name(&mode, comet_length).map(|m| into_handle(Stacker::new(m))).unwrap_or(0)
}

/// A stack saved with stackSave; 0 if the file cannot be loaded.
///
/// # Safety
/// Called by the JVM.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_io_github_jingbiaomei_nightstack_Native_stackLoad(env: *mut JNIEnv, _this: jobject, path: jstring) -> jlong {
    let path = unsafe { from_jstring(env, path) };
    catch_unwind(|| Stacker::load(Path::new(&path))).ok().and_then(|r| r.ok()).map(into_handle).unwrap_or(0)
}

/// # Safety
/// Called by the JVM with a live handle.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_io_github_jingbiaomei_nightstack_Native_stackInfo(env: *mut JNIEnv, _this: jobject, handle: jlong) -> jstring {
    let s = match unsafe { stacker(handle) } {
        Some(st) => info(st).to_string(),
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
pub unsafe extern "system" fn Java_io_github_jingbiaomei_nightstack_Native_stackAdd(
    env: *mut JNIEnv,
    _this: jobject,
    handle: jlong,
    fds: jintArray,
) -> jstring {
    // SAFETY: valid env and array from the JVM.
    let fds: Vec<jint> = unsafe {
        let n = ((**env).v1_1.GetArrayLength)(env, fds).max(0);
        let mut buf = vec![0 as jint; n as usize];
        ((**env).v1_1.GetIntArrayRegion)(env, fds, 0, n, buf.as_mut_ptr());
        buf
    };
    let st = unsafe { stacker(handle) };
    let s = guarded(move || {
        // Read every file first, so each descriptor is closed even if there is no stack.
        let files: Vec<Result<Vec<u8>, String>> = fds
            .into_par_iter()
            .map(|fd| {
                if fd < 0 {
                    return Err("no file descriptor".to_string());
                }
                // SAFETY: the app detached each descriptor for us, so we are its only owner.
                unsafe { read_fd(fd) }.map_err(|e| format!("reading the file: {e}"))
            })
            .collect();
        let Some(st) = st else {
            return json!({ "error": "no stack" }).to_string();
        };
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
        let mut added = st.add_jpegs(&readable).into_iter();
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

/// Saves a small JPEG of the stack so far, at most `max_side` pixels on its longer side.
///
/// # Safety
/// Called by the JVM with a live handle.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_io_github_jingbiaomei_nightstack_Native_stackPreview(
    env: *mut JNIEnv,
    _this: jobject,
    handle: jlong,
    path: jstring,
    max_side: jint,
) -> jstring {
    let path = unsafe { from_jstring(env, path) };
    let st = unsafe { stacker(handle) };
    let s = guarded(move || {
        let Some(img) = st.and_then(|st| st.preview(max_side.max(16) as usize)) else {
            return json!({ "error": "nothing stacked yet" }).to_string();
        };
        match write_jpeg(&img, Path::new(&path), 88) {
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
pub unsafe extern "system" fn Java_io_github_jingbiaomei_nightstack_Native_stackSave(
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
pub unsafe extern "system" fn Java_io_github_jingbiaomei_nightstack_Native_stackWrite(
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
    let st = unsafe { stacker(handle) };
    let s = guarded(move || {
        let Some(st) = st else {
            return json!({ "error": "no stack" }).to_string();
        };
        let start = std::time::Instant::now();
        let written = match format.as_str() {
            "jpeg" => st.result_u8().ok_or("nothing stacked".to_string()).and_then(|img| write_jpeg(&img, Path::new(&path), quality.clamp(1, 100) as u8)),
            "tiff" => st.result_u16().ok_or("nothing stacked".to_string()).and_then(|img| write_tiff16(&img, Path::new(&path), orientation.clamp(1, 8) as u16)),
            other => Err(format!("unknown format {other:?}")),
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
pub unsafe extern "system" fn Java_io_github_jingbiaomei_nightstack_Native_stackFree(_env: *mut JNIEnv, _this: jobject, handle: jlong) {
    if handle != 0 {
        // SAFETY: the handle came from Box::into_raw and is freed only here.
        drop(unsafe { Box::from_raw(handle as *mut Stacker) });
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
    fn panics_become_errors() {
        let s = guarded(|| panic!("boom"));
        assert!(s.contains("engine crashed: boom"));
    }
}
