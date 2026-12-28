package io.github.jingbiaomei.timestack

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.ImageDecoder
import android.net.Uri
import android.provider.MediaStore
import android.util.Log
import android.util.LruCache
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import kotlin.math.max

/**
 * A finished stack, time lapse, or both. Its picture and video are in the gallery (a time lapse has no
 * picture); a preview is kept in the app.
 */
data class HistoryEntry(
    val id: String,
    /** When it finished, in milliseconds since 1970. */
    val finished: Long,
    val mode: String,
    val cometLength: Float,
    val frames: Int,
    val skipped: List<Skipped>,
    val seconds: Double,
    val picture: Saved?,
    val video: Saved?,
    /** Why the video asked for was not made, or is smaller than asked. */
    val videoNote: String?,
    /** Made as a time lapse: the video is what was asked for. */
    val timeLapse: Boolean = false,
    /** The video's frames per second. */
    val fps: Int? = null,
    /** How long the video lasts. */
    val videoSeconds: Double? = null,
    /** HDR: the names of the photos blurred by camera shake. */
    val blurred: List<String> = emptyList(),
    val nightWarning: String? = null,
) {
    val isTiff get() = picture?.mime == "image/tiff"
    val isDng get() = picture?.mime == "image/x-adobe-dng"
    val make get() = when {
        timeLapse -> Make.TimeLapse
        video != null -> Make.Both
        else -> Make.Stack
    }

    /** The picture, or for a time lapse without one, the video. */
    val main: Saved? get() = picture ?: video

    fun toJson(): JSONObject = JSONObject()
        .put("id", id)
        .put("finished", finished)
        .put("mode", mode)
        .put("comet_length", cometLength.toDouble())
        .put("frames", frames)
        .put("skipped", JSONArray(skipped.map { JSONObject().put("name", it.name).put("reason", it.reason) }))
        .put("seconds", seconds)
        .put("time_lapse", timeLapse)
        .put("blurred", JSONArray(blurred))
        .apply {
            nightWarning?.let { put("night_warning", it) }
            picture?.let { put("picture", it.toJson()) }
            fps?.let { put("fps", it) }
            videoSeconds?.let { put("video_seconds", it) }
            video?.let { put("video", it.toJson()) }
            videoNote?.let { put("video_note", it) }
        }

    companion object {
        fun fromJson(o: JSONObject): HistoryEntry {
            val skipped = o.optJSONArray("skipped") ?: JSONArray()
            val blurred = o.optJSONArray("blurred") ?: JSONArray()
            return HistoryEntry(
                id = o.getString("id"),
                finished = o.getLong("finished"),
                mode = o.getString("mode"),
                cometLength = o.optDouble("comet_length", 30.0).toFloat(),
                frames = o.getInt("frames"),
                skipped = (0 until skipped.length()).map {
                    skipped.getJSONObject(it).let { s -> Skipped(s.getString("name"), s.getString("reason")) }
                },
                seconds = o.optDouble("seconds", 0.0),
                picture = o.optJSONObject("picture")?.let(::savedFromJson),
                video = o.optJSONObject("video")?.let(::savedFromJson),
                videoNote = o.optString("video_note").ifEmpty { null },
                timeLapse = o.optBoolean("time_lapse", false),
                fps = o.optInt("fps").takeIf { it > 0 },
                videoSeconds = o.optDouble("video_seconds").takeIf { it > 0 },
                nightWarning = o.optString("night_warning").ifEmpty { null },
                blurred = (0 until blurred.length()).map { blurred.getString(it) },
            )
        }
    }
}

private fun Saved.toJson(): JSONObject = JSONObject().put("uri", uri.toString()).put("mime", mime).put("location", location)

private fun savedFromJson(o: JSONObject) = Saved(Uri.parse(o.getString("uri")), o.getString("mime"), o.getString("location"))

/**
 * The stacks and time lapses made on this phone, newest first, for the home screen. Kept as JSON in
 * the app's files with a preview of each; an entry whose files have gone from the gallery is dropped
 * by [prune].
 */
object History {
    private const val THUMB_SIDE = 800

    /** The most pixels, and the longest side, that the viewer decodes a whole picture at: safe to draw. */
    private const val VIEW_PIXELS = 16L shl 20
    private const val VIEW_SIDE = 8192

    private val _entries = MutableStateFlow<List<HistoryEntry>>(emptyList())
    val entries: StateFlow<List<HistoryEntry>> = _entries.asStateFlow()

    @Volatile private var loaded = false
    private val thumbs = object : LruCache<String, Bitmap>(32 shl 20) {
        override fun sizeOf(key: String, value: Bitmap) = value.allocationByteCount
    }

    private fun dir(context: Context) = File(context.filesDir, "history").apply { mkdirs() }
    private fun listFile(context: Context) = File(dir(context), "history.json")
    private fun previewFile(context: Context, id: String) = File(dir(context), "$id.jpg")

    fun find(id: String): HistoryEntry? = _entries.value.firstOrNull { it.id == id }

    /** Reads the list the first time; call off the main thread. */
    @Synchronized
    fun load(context: Context) {
        if (loaded) return
        loaded = true
        val file = listFile(context)
        if (!file.exists()) return
        _entries.value = runCatching {
            val a = JSONArray(file.readText())
            (0 until a.length()).mapNotNull { runCatching { HistoryEntry.fromJson(a.getJSONObject(it)) }.getOrNull() }
        }.onFailure { Log.i(StackJob.TAG, "History not read: ${it.message}") }.getOrDefault(emptyList())
    }

    /** Adds a finished stack, with [preview] (already upright) to show it by. */
    @Synchronized
    fun add(context: Context, entry: HistoryEntry, preview: Bitmap?) {
        load(context)
        preview?.let { bitmap ->
            runCatching { previewFile(context, entry.id).outputStream().use { bitmap.compress(Bitmap.CompressFormat.JPEG, 90, it) } }
                .onFailure { Log.i(StackJob.TAG, "Preview not kept: ${it.message}") }
        }
        _entries.value = listOf(entry) + _entries.value.filter { it.id != entry.id }
        write(context)
    }

    /** Forgets a stack (its files in the gallery are not touched). */
    @Synchronized
    fun remove(context: Context, id: String) {
        load(context)
        previewFile(context, id).delete()
        nightFolder(context, id).deleteRecursively()
        thumbs.remove(id)
        _entries.value = _entries.value.filter { it.id != id }
        write(context)
    }

    /**
     * Drops entries whose picture (or, for a time lapse, video) is no longer in the gallery, and
     * forgets other videos that have gone.
     */
    fun prune(context: Context) {
        load(context)
        for (entry in _entries.value) {
            val main = entry.main
            if (main == null || !exists(context, main.uri)) {
                remove(context, entry.id)
            } else if (entry.video != null && entry.video != main && !exists(context, entry.video.uri)) {
                synchronized(this) {
                    _entries.value = _entries.value.map { if (it.id == entry.id) it.copy(video = null) else it }
                    write(context)
                }
            }
        }
    }

    private fun exists(context: Context, uri: Uri): Boolean = runCatching {
        context.contentResolver.query(uri, arrayOf(MediaStore.MediaColumns._ID), null, null, null)?.use { it.count > 0 } ?: false
    }.getOrDefault(true) // If the gallery cannot be asked, keep the entry.

    private fun write(context: Context) {
        val file = listFile(context)
        val tmp = File(file.path + ".tmp")
        tmp.writeText(JSONArray(_entries.value.map { it.toJson() }).toString())
        tmp.renameTo(file)
    }

    fun cachedThumbnail(id: String): Bitmap? = thumbs.get(id)

    /** A small picture for the list; call off the main thread. */
    fun thumbnail(context: Context, id: String): Bitmap? {
        thumbs.get(id)?.let { return it }
        val file = previewFile(context, id)
        if (!file.exists()) return null
        val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeFile(file.path, bounds)
        var sample = 1
        while (max(bounds.outWidth, bounds.outHeight) / (sample * 2) >= THUMB_SIDE) sample *= 2
        return BitmapFactory.decodeFile(file.path, BitmapFactory.Options().apply { inSampleSize = sample })
            ?.also { thumbs.put(id, it) }
    }

    /** The preview kept when the stack finished; call off the main thread. */
    fun preview(context: Context, id: String): Bitmap? =
        previewFile(context, id).takeIf { it.exists() }?.let { BitmapFactory.decodeFile(it.path) }

    /**
     * The picture itself from the gallery, a big one reduced 2, 4 or 8 times ([FullPicture] has the
     * rest), or null if there is none, Android cannot read it (a 16-bit TIFF) or it has gone. Call off
     * the main thread.
     */
    fun picture(context: Context, entry: HistoryEntry): Bitmap? {
        val picture = entry.picture?.takeIf { it.mime == "image/jpeg" } ?: return null
        return runCatching {
            ImageDecoder.decodeBitmap(ImageDecoder.createSource(context.contentResolver, picture.uri)) { decoder, info, _ ->
                val (width, height) = info.size.width to info.size.height
                var sample = 1
                // Only halving averages the pixels; by 3 or 5, Android just leaves most of them out.
                while (width.toLong() / sample * (height / sample) > VIEW_PIXELS || max(width, height) / sample > VIEW_SIDE) sample *= 2
                decoder.setTargetSampleSize(sample)
            }
        }.onFailure { Log.i(StackJob.TAG, "Picture not read: ${it.message}") }.getOrNull()
    }
}
