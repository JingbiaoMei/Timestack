//! One blocking call on the service thread. Kotlin owns the private folder,
//! including the copies of document-provider streams (which may not seek).

use super::*;
use jni_sys::jvalue;
use timestack_core::nightscape::{make, save, Progress};

fn run(dir: &Path, count: usize, tiff: bool, edits: &str, progress: impl FnMut(Progress) -> bool) -> Result<String, String> {
    let output = dir.join(if tiff { "result.tif" } else { "result.jpg" });
    let preview = dir.join("preview.jpg");
    let info = if edits.is_empty() {
        let files: Vec<_> = (0..count).map(|i| dir.join(format!("input-{i}"))).collect();
        make(&files, dir, progress)?
    } else {
        json!({})
    };
    let strokes = if edits.is_empty() { Vec::new() } else { serde_json::from_str(edits).map_err(|e| format!("brush: {e}"))? };
    save(dir, &strokes, &output, Some(&preview), 95)?;
    Ok(info.to_string())
}

/// # Safety
/// Called by the JVM with live strings and a NightProgress callback.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_io_github_jingbiaomei_timestack_Native_nightscape(
    env: *mut JNIEnv,
    _this: jobject,
    dir: jstring,
    count: jint,
    tiff: jboolean,
    edits: jstring,
    callback: jobject,
) -> jstring {
    let dir = unsafe { from_jstring(env, dir) };
    let edits = unsafe { from_jstring(env, edits) };
    // SAFETY: this method and every progress call run on the calling thread.
    // The local references remain valid until the method returns.
    let jni = unsafe { &(**env).v1_1 };
    let class = unsafe { (jni.GetObjectClass)(env, callback) };
    let method = unsafe { (jni.GetMethodID)(env, class, c"update".as_ptr(), c"(II)Z".as_ptr()) };
    if method.is_null() { return std::ptr::null_mut(); }
    let progress = |p| {
        let (done, rows) = match p {
            Progress::Reading(i, _) => (i as jint, 0),
            Progress::Stacking(i, n) => (i as jint, n as jint),
            Progress::Saving => (count, -1),
        };
        let args = [jvalue { i: done }, jvalue { i: rows }];
        unsafe { (jni.CallBooleanMethodA)(env, callback, method, args.as_ptr()) }
    };
    let result = guarded(|| run(Path::new(&dir), count.max(0) as usize, tiff, &edits, progress)
        .unwrap_or_else(|e| json!({"error": e}).to_string()));
    unsafe { to_jstring(env, &result) }
}
