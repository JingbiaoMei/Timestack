package io.github.jingbiaomei.nightstack

/**
 * The Rust engine (`core/`, bridged by `android/native/`). Results come back as JSON strings.
 * Every call blocks, some for seconds: call them off the main thread.
 */
object Native {
    init {
        System.loadLibrary("nightstack_jni")
    }

    external fun version(): String

    /** Worker threads the engine uses. */
    external fun threads(): Int

    /** Synthetic 61 MP work: alignment warp, lighten blend, 20-frame sigma-clipped mean. */
    external fun benchCompute(): String

    /** Writes [mb] MB into [dir], flushes it to storage and reads it back. */
    external fun benchStorage(dir: String, mb: Int): String

    /** Reads the file behind [fd] and times decoding it. Takes ownership of [fd] and closes it. */
    external fun benchFile(fd: Int): String

    external fun heatStart()

    /** One heat-test step (a 61 MP warp); its time in milliseconds, or -1 if not started. */
    external fun heatStep(): Double

    external fun heatStop()

    // Stacking. A stack lives in the engine; Kotlin holds a handle to it, uses it from one thread at
    // a time and frees it with stackFree.

    /** A new stack: [mode] is lighten, comet or mean. Returns 0 for an unknown mode. */
    external fun stackNew(mode: String, cometLength: Float): Long

    /** A stack saved with [stackSave]; 0 if it cannot be loaded. */
    external fun stackLoad(path: String): Long

    /** `{"mode", "frames", "width", "height", "batch", "note"}`; `batch` is how many files to add at once. */
    external fun stackInfo(handle: Long): String

    /**
     * Adds JPEG files in order. Takes ownership of every descriptor and closes it (-1 for a file that
     * could not be opened). Returns stackInfo plus `errors`: null or a message per file; a file with
     * a message was skipped.
     */
    external fun stackAdd(handle: Long, fds: IntArray): String

    /** Saves a small JPEG of the stack so far, at most [maxSide] pixels on its longer side. */
    external fun stackPreview(handle: Long, path: String, maxSide: Int): String

    /** Saves the stack so far with [note] (JSON), to carry on later with [stackLoad]. */
    external fun stackSave(handle: Long, path: String, note: String): String

    /** Saves the result: [format] "jpeg" (at [quality]) or "tiff" (16-bit, tagged with [orientation]). */
    external fun stackWrite(handle: Long, path: String, format: String, quality: Int, orientation: Int): String

    external fun stackFree(handle: Long)
}
