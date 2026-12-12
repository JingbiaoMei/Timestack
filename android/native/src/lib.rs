//! The functions behind the Kotlin object `io.github.jingbiaomei.nightstack.Native`.
//!
//! Results cross into Kotlin as JSON strings, so this layer stays thin. A panic in the engine is
//! caught here and returned as `{"error": ...}` instead of crashing the app.

use std::ffi::{CStr, CString};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::Mutex;

use jni_sys::{JNIEnv, jdouble, jint, jobject, jstring};
use nightstack_core::bench;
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
