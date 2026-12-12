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
}
