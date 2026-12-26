package io.github.jingbiaomei.timestack

/**
 * The Rust engine (`core/`, bridged by `android/native/`). Results come back as JSON strings.
 * Every call blocks, some for seconds: call them off the main thread.
 */
object Native {
    init {
        System.loadLibrary("timestack_jni")
    }

    external fun version(): String

    external fun nightscape(folder: String, count: Int, tiff: Boolean, edits: String, progress: NightProgress): String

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

    /**
     * A new stack: [mode] is lighten, comet, mean, latest, darken, median (without passers-by,
     * which keeps every photo in [frameDir] until it is finished) or hdr. With [lineUp], each photo is
     * moved to fit the first one, and left out if it does not (mean, median and hdr). Returns 0 for an
     * unknown mode.
     */
    external fun stackNew(mode: String, cometLength: Float, lineUp: Boolean, frameDir: String): Long

    /**
     * Which of these JPEGs is the exposure in the middle, to give an HDR stack first. Takes ownership of
     * every descriptor and closes it (-1 for a file that could not be opened).
     */
    external fun middleExposure(fds: IntArray): Int

    /** A stack saved with [stackSave]; 0 if it cannot be loaded. */
    external fun stackLoad(path: String): Long

    /** Memory decoded photos may use while waiting to be added (1 GB unless set); more lets more cores decode. */
    external fun stackSetDecodeMemory(handle: Long, bytes: Long)

    /**
     * `{"mode", "frames", "width", "height", "batch", "blurred", "note"}`; `batch` is how many files to add
     * at once, `blurred` the numbers of the frames blurred by camera shake (hdr).
     */
    external fun stackInfo(handle: Long): String

    /**
     * Adds JPEG files in order. Takes ownership of every descriptor and closes it (-1 for a file that
     * could not be opened). Returns stackInfo plus `errors`: null or a message per file; a file with
     * a message was skipped.
     */
    external fun stackAdd(handle: Long, fds: IntArray): String

    /**
     * Finishes the next strip of a stack without passers-by: `{"done", "total"}` in rows, equal once
     * finished (at once for every other kind), or `{"error"}`. Call it until done before [stackWrite].
     */
    external fun stackFinishStep(handle: Long): String

    /** Saves a small JPEG of the stack so far, at most [maxSide] pixels on its longer side. */
    external fun stackPreview(handle: Long, path: String, maxSide: Int): String

    /** Saves the stack so far with [note] (JSON), to carry on later with [stackLoad]. */
    external fun stackSave(handle: Long, path: String, note: String): String

    /** Saves the result: [format] "jpeg" (at [quality]) or "tiff" (16-bit, tagged with [orientation]). */
    external fun stackWrite(handle: Long, path: String, format: String, quality: Int, orientation: Int): String

    external fun stackFree(handle: Long)

    // Video of the stack growing (or of the photos). Once a photo is in: videoSize, set up the encoder,
    // stackVideoStart.
    // After that each photo stackAdd adds leaves a frame waiting for stackVideoNext.

    /** `{"width", "height"}` of the video for photos of [width] x [height]; [shortSide] 2160 (4K) or 1080 (HD). */
    external fun videoSize(width: Int, height: Int, shortSide: Int): String

    /**
     * Starts the video of the stack growing, or if [plain], of the photos as they are: the stack so far
     * (after the first photo, that photo) is its first frame, waiting for [stackVideoNext].
     */
    external fun stackVideoStart(handle: Long, width: Int, height: Int, plain: Boolean): String

    /** Video frames waiting for [stackVideoNext]. */
    external fun stackVideoWaiting(handle: Long): Int

    /**
     * Writes the next waiting frame, or the last one [again], into an encoder input image's YUV 4:2:0
     * planes (direct buffers). Returns null when written, otherwise why not.
     */
    external fun stackVideoNext(
        handle: Long,
        y: java.nio.ByteBuffer,
        yRowStride: Int,
        yPixelStride: Int,
        u: java.nio.ByteBuffer,
        v: java.nio.ByteBuffer,
        uvRowStride: Int,
        uvPixelStride: Int,
        again: Boolean,
    ): String?
}
