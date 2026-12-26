package io.github.jingbiaomei.timestack

import android.content.Context
import android.graphics.BitmapFactory
import android.os.SystemClock
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.isActive
import org.json.JSONObject
import java.io.File

internal const val NIGHT = "nightscape"

internal fun rawPhoto(name: String) = name.substringAfterLast('.', "").lowercase() in
    setOf("arw", "sr2", "nef", "nrw", "dng", "cr2", "pef", "srw", "3fr", "erf", "iiq")

internal fun nightInputError(inputs: List<StackInput>): Int? {
    val raw = inputs.count { rawPhoto(it.name) }
    val jpeg = inputs.count { it.name.endsWith(".jpg", true) || it.name.endsWith(".jpeg", true) }
    return if (raw + jpeg != inputs.size || (raw > 0 && jpeg > 0)) R.string.night_file_types else null
}

internal fun nightWarning(code: String): Int = when (code) {
    "border" -> R.string.night_check_border
    "few" -> R.string.night_few
    "moved" -> R.string.night_moved
    "clouds" -> R.string.night_clouds
    else -> R.string.night_stars
}

internal fun nightFolder(context: Context, id: String) = File(context.cacheDir, "nightscape/$id")

/** A provider may return a pipe. Copy it once so the hot pixel scan can seek back to a photo. */
internal suspend fun runNight(
    context: Context,
    spec: StackSpec,
    update: (done: Int, finishing: Float?, saving: Boolean) -> Unit,
): HistoryEntry {
    val clock = SystemClock.elapsedRealtime()
    val work = nightFolder(context, "working")
    work.deleteRecursively()
    check(work.mkdirs())
    val job = currentCoroutineContext()
    val count = spec.inputs.size
    val tiff = spec.format == "tiff"
    try {
        spec.inputs.forEachIndexed { i, input ->
            job.ensureActive()
            val source = context.contentResolver.openInputStream(input.uri) ?: error(context.getString(R.string.could_not_open))
            source.use { stream ->
                File(work, "input-$i").outputStream().use { out ->
                    val buffer = ByteArray(1 shl 20)
                    while (true) {
                        job.ensureActive()
                        val size = stream.read(buffer)
                        if (size < 0) break
                        out.write(buffer, 0, size)
                    }
                }
            }
        }
        var spaceError: String? = null
        val feedback = NightProgress { done, rows ->
            if (rows == 0 && done > 0) {
                File(work, "input-${done - 1}").delete()
                if (done == 1) {
                    val bytes = File(work, "frame-0").length() * maxOf(count - 1, 3) + (256L shl 20)
                    val free = work.usableSpace
                    if (bytes > free) {
                        spaceError = context.getString(R.string.no_room, context.getString(R.string.kind_nightscape), bytes / 1e9, free / 1e9)
                    }
                }
            }
            if (job.isActive && spaceError == null) {
                val fraction = if (rows > 0) done.toFloat() / rows else null
                quietly { update(if (rows == 0) done else count, fraction, rows < 0) }
                true
            } else false
        }
        val result = JSONObject(Native.nightscape(work.path, count, tiff, "", feedback))
        job.ensureActive()
        spaceError?.let { error(it) }
        if (result.has("error")) error(result.getString("error"))
        val warning = result.optString("warning").takeIf { !result.isNull("warning") }
        val now = System.currentTimeMillis()
        val name = spec.inputs.minOf { it.name }.substringBeforeLast('.') + "_nightscape_$count"
        val picture = publishNight(context, work, name, tiff)
        val entry = HistoryEntry(
            now.toString(), now, NIGHT, 0f, count, emptyList(), (SystemClock.elapsedRealtime() - clock) / 1000.0,
            picture, null, null, nightWarning = warning ?: "border".takeIf { result.optBoolean("check_border") },
        )
        History.add(context, entry, BitmapFactory.decodeFile(File(work, "preview.jpg").path))
        // Retain at most one pair of full-size layers. They may also be evicted
        // by Android. The gallery pictures are independent of them.
        if (warning == null) {
            work.parentFile?.listFiles()?.filter { it != work }?.forEach { it.deleteRecursively() }
            work.renameTo(nightFolder(context, entry.id))
        }
        return entry
    } finally {
        work.deleteRecursively()
    }
}

private fun publishNight(context: Context, folder: File, stem: String, tiff: Boolean): Saved {
    val ext = if (tiff) ".tif" else ".jpg"
    val mime = if (tiff) "image/tiff" else "image/jpeg"
    val file = File(folder, "result$ext")
    val (uri, name) = StackJob.saveToGallery(context, file, stem + ext, mime)
    file.delete()
    return Saved(uri, mime, "Pictures/Timestack/$name")
}

internal fun saveNightCopy(context: Context, entry: HistoryEntry, strokes: String): HistoryEntry {
    val work = nightFolder(context, entry.id)
    val result = JSONObject(Native.nightscape(work.path, 0, entry.isTiff, strokes, NightProgress { _, _ -> true }))
    if (result.has("error")) error(result.getString("error"))
    val stem = entry.picture!!.location.substringAfterLast('/').substringBeforeLast('.')
    val saved = publishNight(context, work, stem, entry.isTiff)
    val now = System.currentTimeMillis()
    val copy = entry.copy(id = now.toString(), finished = now, picture = saved, nightWarning = null)
    History.add(context, copy, BitmapFactory.decodeFile(File(work, "preview.jpg").path))
    File(work, "strokes.json").writeText(strokes)
    work.renameTo(nightFolder(context, copy.id))
    return copy
}
