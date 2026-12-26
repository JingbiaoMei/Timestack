package io.github.jingbiaomei.timestack

import androidx.annotation.Keep

/** Called on the service thread between photos and strips. False cancels the job. */
@Keep
class NightProgress(private val progress: (Int, Int) -> Boolean) {
    fun update(done: Int, rows: Int): Boolean = progress(done, rows)
}
