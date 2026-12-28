package io.github.jingbiaomei.timestack

import android.app.ActivityManager
import android.content.ContentValues
import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Matrix
import android.media.Image
import android.net.Uri
import android.os.Environment
import android.os.ParcelFileDescriptor
import android.os.SystemClock
import android.provider.MediaStore
import android.util.Log
import androidx.exifinterface.media.ExifInterface
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Job
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import org.json.JSONArray
import org.json.JSONObject
import java.io.File

/** Runs [block], ignoring any exception: for best-effort steps such as giving back a permission. */
internal inline fun quietly(block: () -> Unit) {
    try {
        block()
    } catch (_: Exception) {
    }
}

/** One photo to stack. */
data class StackInput(val uri: Uri, val name: String)

/**
 * A video with a frame for each photo at [fps], showing the stack after that photo, or if [plain], the
 * photo as it is. [shortSide] is the height of a landscape video, 2160 for 4K or 1080 for HD.
 */
data class VideoSpec(val shortSide: Int, val fps: Int, val plain: Boolean = false) {
    fun toJson(): JSONObject = JSONObject().put("short_side", shortSide).put("fps", fps).put("plain", plain)

    companion object {
        fun fromJson(o: JSONObject?): VideoSpec? = o?.let {
            VideoSpec(it.optInt("short_side", 2160), it.optInt("fps", 30).coerceIn(1, 120), it.optBoolean("plain", false))
        }
    }
}

/** What a job makes from the photos: a picture, a video, or both. */
enum class Make { Stack, TimeLapse, Both }

/**
 * What to stack and how. It is saved as JSON before the job starts, so a job stopped part way
 * (the app closed by Android, the phone restarted) can carry on from its last checkpoint.
 *
 * [grants] are the folder or file permissions taken for [inputs], released when no longer needed.
 * A [timeLapse] saves only its [video]; otherwise the picture is saved, and the video too if asked.
 */
data class StackSpec(
    val mode: String,
    val cometLength: Float,
    val format: String,
    val inputs: List<StackInput>,
    val grants: List<Uri> = emptyList(),
    val video: VideoSpec? = null,
    val timeLapse: Boolean = false,
    /** Move each photo to fit the others, for photos taken by hand; see [canLineUp]. */
    val lineUp: Boolean = false,
) {
    val picture get() = !timeLapse
    /** The video shows the photos as they are: asked for, or the stack cannot be shown building up. */
    val plainVideo get() = video?.plain == true || (video != null && (mode == "median" || mode == "hdr"))
    val make get() = when {
        timeLapse -> Make.TimeLapse
        video != null -> Make.Both
        else -> Make.Stack
    }

    fun toJson(): JSONObject = JSONObject()
        .put("mode", mode)
        .put("comet_length", cometLength.toDouble())
        .put("format", format)
        .put("time_lapse", timeLapse)
        .put("line_up", lineUp)
        .put("inputs", JSONArray(inputs.map { JSONObject().put("uri", it.uri.toString()).put("name", it.name) }))
        .put("grants", JSONArray(grants.map { it.toString() }))
        .apply { video?.let { put("video", it.toJson()) } }

    companion object {
        /** The kinds of stack photos can be lined up for: the others show how things move past a still camera. */
        fun canLineUp(mode: String) = mode == "mean" || mode == "median" || mode == "hdr"

        fun fromJson(o: JSONObject): StackSpec {
            val inputs = o.getJSONArray("inputs")
            val grants = o.optJSONArray("grants") ?: JSONArray()
            return StackSpec(
                mode = o.getString("mode"),
                cometLength = o.optDouble("comet_length", 30.0).toFloat(),
                format = o.optString("format", "jpeg"),
                inputs = (0 until inputs.length()).map {
                    val i = inputs.getJSONObject(it)
                    StackInput(Uri.parse(i.getString("uri")), i.getString("name"))
                },
                grants = (0 until grants.length()).map { Uri.parse(grants.getString(it)) },
                video = VideoSpec.fromJson(o.optJSONObject("video")),
                timeLapse = o.optBoolean("time_lapse", false),
                lineUp = o.optBoolean("line_up", false),
            )
        }
    }
}

data class Skipped(val name: String, val reason: String)

/** A file saved to the gallery; [location] is its folder and name, for people to find it. */
data class Saved(val uri: Uri, val mime: String, val location: String)

sealed interface StackState {
    data object Idle : StackState

    data class Running(
        /** The stack's mode: lighten, comet, mean, latest, darken, median or hdr. */
        val mode: String,
        val make: Make,
        val done: Int,
        val total: Int,
        val framesPerSecond: Double,
        val preview: Bitmap?,
        val skipped: Int,
        val saving: Boolean = false,
        /** Without passers-by: how far finishing has got, from 0 to 1, once every photo is in. */
        val finishing: Float? = null,
    ) : StackState

    /** Done: the stack is in [History] as [entry]. */
    data class Finished(val entry: HistoryEntry) : StackState

    data class Failed(val message: String) : StackState
}

/**
 * The stacking job. [StackService] runs it in the background; the screen watches [state].
 * Only one job runs at a time.
 */
object StackJob {
    const val TAG = "Timestack"
    private const val CHECKPOINT_EVERY_MS = 30_000L
    private const val PREVIEW_EVERY_MS = 1_500L
    private const val PREVIEW_SIDE = 1600

    /** The preview kept of a 16-bit TIFF, which is all the app can show of it. */
    private const val TIFF_PREVIEW_SIDE = 4096
    private const val JPEG_QUALITY = 95

    /** A video of trails building up ends on the finished picture for this long. */
    private const val VIDEO_HOLD_SECONDS = 2

    /** The most photos a stack without passers-by takes: it compares them all at once. */
    const val MAX_MEDIAN_PHOTOS = 256

    /** Room left free beside the photos a stack without passers-by keeps. */
    private const val SPARE_BYTES = 256L shl 20

    /** How long a video of a stack in [mode], or of the [plain] photos, dwells on its last frame. */
    fun holdSeconds(mode: String, plain: Boolean) = if (mode == "lighten" && !plain) VIDEO_HOLD_SECONDS else 0

    private val _state = MutableStateFlow<StackState>(StackState.Idle)
    val state: StateFlow<StackState> = _state.asStateFlow()

    @Volatile private var current: Job? = null
    @Volatile private var discardOnStop = false
    @Volatile private var logTo: File? = null

    private fun dir(context: Context) = File(context.filesDir, "stack").apply { mkdirs() }
    private fun specFile(context: Context) = File(dir(context), "job.json")
    private fun checkpointFile(context: Context) = File(dir(context), "job.checkpoint")

    /** Saves [spec] and starts the stacking service. Any unfinished job is discarded. */
    fun start(context: Context, spec: StackSpec) {
        clearFiles(context, keep = spec.grants.toSet())
        specFile(context).writeText(spec.toJson().toString())
        _state.value = running(spec, 0, 0.0, null, 0)
        StackService.start(context)
    }

    /** Carries on with the unfinished job (or starts it again, if it makes a video). */
    fun resume(context: Context) {
        val (spec, done) = unfinished(context) ?: return
        _state.value = running(spec, if (spec.video != null) 0 else done, 0.0, null, 0)
        StackService.start(context)
    }

    /** An unfinished job left by a stopped app, and how many photos it has done; null if none. */
    fun unfinished(context: Context): Pair<StackSpec, Int>? {
        if (_state.value is StackState.Running) return null
        val spec = readSpec(context) ?: return null
        val checkpoint = checkpointFile(context)
        val done = if (checkpoint.exists()) {
            runCatching {
                checkpoint.bufferedReader().use { r ->
                    r.readLine() // the file's identification line
                    JSONObject(r.readLine()).optJSONObject("note")?.optInt("done") ?: 0
                }
            }.getOrDefault(0)
        } else 0
        return spec to done
    }

    /** Throws away the unfinished job. */
    fun discard(context: Context) {
        clearFiles(context)
        if (_state.value !is StackState.Running) _state.value = StackState.Idle
    }

    /** Stops the running job and throws it away. */
    fun cancel() {
        discardOnStop = true
        current?.cancel()
    }

    /** Forgets a result or an error that has been seen. */
    fun reset() {
        if (_state.value !is StackState.Running) _state.value = StackState.Idle
    }

    fun attach(job: Job) {
        current = job
    }

    /** The service could not start (Android refused it). */
    fun startFailed(message: String) {
        log("FAILED $message")
        _state.value = StackState.Failed(message)
    }

    private fun running(spec: StackSpec, done: Int, rate: Double, preview: Bitmap?, skipped: Int, saving: Boolean = false, finishing: Float? = null) =
        StackState.Running(spec.mode, spec.make, done, spec.inputs.size, rate, preview, skipped, saving, finishing)

    private fun readSpec(context: Context): StackSpec? =
        runCatching { StackSpec.fromJson(JSONObject(specFile(context).readText())) }.getOrNull()

    /** The job's spec, checkpoint, preview and result, and the photos a stack without passers-by keeps. */
    private fun clearFiles(context: Context, keep: Set<Uri> = emptySet()) {
        readSpec(context)?.grants?.filter { it !in keep }?.forEach {
            quietly { context.contentResolver.releasePersistableUriPermission(it, Intent.FLAG_GRANT_READ_URI_PERMISSION) }
        }
        dir(context).listFiles()?.forEach { it.delete() }
        nightFolder(context, "working").deleteRecursively()
    }

    /**
     * The last job's log is also kept in last-job.log in the app's folder on shared storage, for
     * scripts/phone_stack.sh: some phones (OnePlus) drop an app's log lines once the video encoder
     * has logged a lot.
     */
    private fun newLog(context: Context) {
        logTo = context.getExternalFilesDir(null)?.let { File(it, "last-job.log") }?.also { quietly { it.writeText("") } }
    }

    private fun log(message: String) {
        Log.i(TAG, message)
        logTo?.let { quietly { it.appendText(message + "\n") } }
    }

    /** A job asked for over adb could not start. */
    fun hookFailed(context: Context, message: String) {
        newLog(context)
        log("FAILED $message")
    }

    private fun fail(context: Context, message: String) {
        log("FAILED $message")
        _state.value = StackState.Failed(message)
        clearFiles(context)
    }

    private fun note(done: Int, skipped: List<Skipped>) = JSONObject()
        .put("done", done)
        .put("skipped", JSONArray(skipped.map { JSONObject().put("name", it.name).put("reason", it.reason) }))

    /**
     * Runs the saved job, from its checkpoint if there is one. [onProgress] gets photos done and in
     * all. Cancelling the coroutine keeps a checkpoint to carry on from, unless [cancel] asked to
     * throw the job away. A job that makes a video keeps no checkpoints: a video is made in one go.
     */
    suspend fun run(context: Context, onProgress: (done: Int, total: Int) -> Unit) {
        newLog(context)
        var spec = readSpec(context)
        if (spec == null || spec.inputs.isEmpty()) {
            log("FAILED there is nothing to stack")
            _state.value = StackState.Failed(context.getString(R.string.nothing_to_stack))
            return
        }
        discardOnStop = false
        val total = spec.inputs.size
        if (spec.mode == NIGHT) {
            val night = spec
            log("Stacking $total photos: ${night.mode}")
            try {
                val preview = Thumbnails(context).load(night.inputs[total / 2].uri)
                val entry = runNight(context, night) { done, fraction, saving ->
                    _state.value = running(night, done, 0.0, preview, 0, saving, fraction)
                    onProgress(done, total)
                }
                clearFiles(context)
                entry.nightWarning?.let { log("Check the picture: $it") }
                entry.picture?.let { log("SAVED ${it.location}") }
                log("DONE frames=$total skipped=0 seconds=%.1f".format(entry.seconds))
                _state.value = StackState.Finished(entry)
            } catch (e: CancellationException) {
                log("Cancelled")
                if (discardOnStop) clearFiles(context)
                _state.value = StackState.Idle
                throw e
            } catch (e: Exception) {
                fail(context, e.message ?: e.toString())
            } finally {
                current = null
            }
            return
        }
        if (spec.mode == "median" && total > MAX_MEDIAN_PHOTOS) {
            fail(context, context.resources.getQuantityString(R.plurals.too_many_photos, total, context.resources.modeTitle(spec.mode), MAX_MEDIAN_PHOTOS, total))
            return
        }
        val checkpoint = checkpointFile(context)
        val raw = spec.rawHdr
        if (raw) {
            fileTypeError(spec.inputs)?.let {
                fail(context, context.getString(it))
                return
            }
            // A stopped raw bracket restarts from the saved list. Drop its incomplete frames.
            dir(context).listFiles()?.filter { it.name.startsWith("timestack-frames-") }?.forEach { it.delete() }
        }
        if (spec.video != null || raw) checkpoint.delete()
        var handle = if (checkpoint.exists()) Native.stackLoad(checkpoint.path) else 0L
        var done = 0
        val skipped = mutableListOf<Skipped>()
        if (handle != 0L) {
            val note = JSONObject(Native.stackInfo(handle)).optJSONObject("note")
            done = note?.optInt("done") ?: 0
            note?.optJSONArray("skipped")?.let { a ->
                for (i in 0 until a.length()) a.getJSONObject(i).let { skipped += Skipped(it.getString("name"), it.getString("reason")) }
            }
            log("Carrying on from $done of $total")
        } else {
            if (spec.mode == "hdr") {
                // The others are lined up on the exposure in the middle, and look like it.
                val middle = Native.middleExposure(openAll(context, spec.inputs).first)
                spec = spec.copy(inputs = listOf(spec.inputs[middle]) + spec.inputs.filterIndexed { i, _ -> i != middle })
                specFile(context).writeText(spec.toJson().toString())
            }
            handle = Native.stackNew(spec.engineMode(), spec.cometLength, spec.lineUp, dir(context).path)
            if (handle == 0L) {
                fail(context, context.getString(R.string.unknown_mode, spec.mode))
                return
            }
            val withVideo = spec.video?.let { if (spec.plainVideo) ", with a plain video" else ", with a video" } ?: ""
            log("Stacking $total photos: ${spec.mode}${if (spec.lineUp) ", lined up" else ""}$withVideo" + (if (spec.picture) "" else ", no picture"))
        }

        Native.stackSetDecodeMemory(handle, decodeMemory(context))
        val started = SystemClock.elapsedRealtime()
        val startDone = done
        var orientation = orientationOf(context, spec.inputs.first().uri)
        val previewFile = File(dir(context), "preview.jpg")
        var preview: Bitmap? = null
        var video: VideoOutput? = null
        var videoNote: String? = null
        var roomChecked = spec.mode != "median" && !raw
        try {
            var lastPreview = 0L
            var lastCheckpoint = started
            var loggedTenths = done * 10 / total
            _state.value = running(spec, done, 0.0, null, skipped.size)
            while (done < total) {
                currentCoroutineContext().ensureActive()
                val batchSize = JSONObject(Native.stackInfo(handle)).optInt("batch", 1).coerceAtLeast(1)
                val batch = spec.inputs.subList(done, minOf(total, done + batchSize))
                val (fds, openErrors) = openAll(context, batch)
                val added = JSONObject(Native.stackAdd(handle, fds))
                if (added.has("error")) {
                    fail(context, added.getString("error"))
                    return
                }
                val errors = added.optJSONArray("errors")
                batch.forEachIndexed { i, input ->
                    val reason = openErrors[i] ?: errors?.takeUnless { it.isNull(i) }?.optString(i)
                    if (reason != null) {
                        skipped += Skipped(input.name, if (reason.startsWith("it does not fit")) context.getString(R.string.does_not_fit) else reason)
                        log("Skipped ${input.name}: $reason")
                    }
                }
                done += batch.size

                // Both disk-backed kinds keep uncompressed frames. A full-size TIFF or DNG
                // needs room for the temporary output and its copy in the gallery.
                if (!roomChecked && added.optInt("frames") > 0) {
                    roomChecked = true
                    if (raw) orientation = added.getInt("orientation")
                    val photoBytes = added.getLong("width") * added.getLong("height") * (if (raw) 6 else 3)
                    val copies = if (raw && spec.format != "jpeg") 2 else 0
                    val needed = photoBytes * (total - added.getInt("frames") + copies) + SPARE_BYTES
                    val free = dir(context).usableSpace
                    if (free < needed) {
                        fail(context, context.getString(R.string.no_room, context.resources.modeTitle(spec.mode), needed / 1e9, free / 1e9))
                        return
                    }
                }

                // The video starts once a photo is in (its size sets the video's), then takes a frame
                // per photo. If it fails, the picture is still made; without a picture, the job fails.
                if (spec.video != null && videoNote == null) {
                    try {
                        if (video == null && added.optInt("frames") > 0) {
                            val (out, note) = startVideo(context, spec, spec.video, handle, orientation)
                            video = out
                            videoNote = note
                        }
                        video?.let { feed(handle, it.writer) }
                    } catch (e: Exception) {
                        video?.let { discardVideo(context, it) }
                        video = null
                        if (!spec.picture) {
                            fail(context, context.getString(R.string.video_failed, e.message ?: e.toString()))
                            return
                        }
                        videoNote = noVideo(context, e)
                        log(videoNote)
                    }
                }

                val now = SystemClock.elapsedRealtime()
                val rate = (done - startDone) * 1000.0 / (now - started).coerceAtLeast(1)
                if (now - lastPreview >= PREVIEW_EVERY_MS || done == total) {
                    preview = makePreview(handle, previewFile, orientation) ?: preview
                    lastPreview = SystemClock.elapsedRealtime()
                }
                if (spec.video == null && !raw && now - lastCheckpoint >= CHECKPOINT_EVERY_MS && done < total) {
                    val saved = JSONObject(Native.stackSave(handle, checkpoint.path, note(done, skipped).toString()))
                    if (saved.has("error")) log("Checkpoint: ${saved.getString("error")}")
                    lastCheckpoint = SystemClock.elapsedRealtime()
                }
                _state.value = running(spec, done, rate, preview, skipped.size)
                onProgress(done, total)
                if (done * 10 / total > loggedTenths) {
                    loggedTenths = done * 10 / total
                    log("$done of $total, %.1f photos/s".format(rate))
                }
            }

            val stacked = JSONObject(Native.stackInfo(handle))
            val frames = stacked.optInt("frames")
            // The engine counts the photos it took; the skipped ones are not among them.
            val used = spec.inputs.map { it.name } - skipped.map { it.name }.toSet()
            val blurred = stacked.optJSONArray("blurred")?.let { a -> (0 until a.length()).mapNotNull { used.getOrNull(a.getInt(it)) } }.orEmpty()
            if (blurred.isNotEmpty()) log("Blurred: ${blurred.joinToString()}")
            if (raw && frames == 1) {
                fail(context, context.getString(R.string.keep_at_least_2))
                return
            }
            if (frames == 0) {
                fail(
                    context,
                    skipped.firstOrNull()?.let { context.getString(R.string.none_stacked_because, it.name, it.reason) }
                        ?: context.getString(R.string.none_stacked),
                )
                return
            }

            // Without passers-by compares every photo at once, strip by strip, now they are all in.
            val finishStart = SystemClock.elapsedRealtime()
            var lastStep = finishStart
            while (true) {
                currentCoroutineContext().ensureActive()
                val step = JSONObject(Native.stackFinishStep(handle))
                if (step.has("error")) {
                    fail(context, step.getString("error"))
                    return
                }
                val (rows, all) = step.getInt("done") to step.getInt("total")
                if (rows >= all) break
                val now = SystemClock.elapsedRealtime()
                if (lastStep == finishStart) log("Finishing $all rows")
                if (now - lastPreview >= PREVIEW_EVERY_MS) {
                    preview = makePreview(handle, previewFile, orientation) ?: preview
                    lastPreview = SystemClock.elapsedRealtime()
                }
                if (spec.video == null && !raw && now - lastCheckpoint >= CHECKPOINT_EVERY_MS) {
                    val saved = JSONObject(Native.stackSave(handle, checkpoint.path, note(done, skipped).toString()))
                    if (saved.has("error")) log("Checkpoint: ${saved.getString("error")}")
                    lastCheckpoint = SystemClock.elapsedRealtime()
                }
                lastStep = now
                _state.value = running(spec, done, 0.0, preview, skipped.size, finishing = rows.toFloat() / all)
                onProgress(rows, all)
            }
            if (lastStep != finishStart) {
                log("Finished in %.1f s".format((SystemClock.elapsedRealtime() - finishStart) / 1000.0))
                preview = makePreview(handle, previewFile, orientation) ?: preview
            }
            _state.value = running(spec, done, 0.0, preview, skipped.size, saving = true)
            if (spec.picture && spec.format != "jpeg") preview = makePreview(handle, previewFile, orientation, TIFF_PREVIEW_SIDE) ?: preview

            var savedVideo: Saved? = null
            var videoSeconds: Double? = null
            video?.let { v ->
                try {
                    val videoStart = SystemClock.elapsedRealtime()
                    // Trails building up end on the finished picture for a moment.
                    repeat(v.fps * holdSeconds(spec.mode, spec.plainVideo)) { v.writer.frame { fill(handle, it, again = true) } }
                    v.writer.finish()
                    videoSeconds = v.writer.frames.toDouble() / v.fps
                    savedVideo = publishVideo(context, v, outputName(spec, frames, video = true) + ".mp4")
                    log("Finished the video (${v.writer.frames} frames) in %.1f s".format((SystemClock.elapsedRealtime() - videoStart) / 1000.0))
                } catch (e: Exception) {
                    discardVideo(context, v)
                    video = null
                    if (!spec.picture) {
                        fail(context, context.getString(R.string.video_failed, e.message ?: e.toString()))
                        return
                    }
                    videoNote = noVideo(context, e)
                    log(videoNote)
                }
                video = null
            }

            val picture = if (spec.picture) savePicture(context, spec, handle, frames, orientation) ?: return else null
            val seconds = (SystemClock.elapsedRealtime() - started) / 1000.0
            // The photos are no longer needed: give back the permission to read them.
            clearFiles(context)
            val now = System.currentTimeMillis()
            val entry = HistoryEntry(
                now.toString(), now, spec.mode, spec.cometLength, frames, skipped.toList(), seconds, picture, savedVideo, videoNote,
                timeLapse = spec.timeLapse, fps = spec.video?.fps, videoSeconds = videoSeconds, blurred = blurred,
            )
            try {
                History.add(context, entry, preview)
            } catch (e: Exception) {
                log("Not added to the list of stacks: ${e.message}")
            }
            _state.value = StackState.Finished(entry)
            picture?.let { log("SAVED ${it.location}") }
            savedVideo?.let { log("SAVED ${it.location}") }
            log("DONE frames=$frames skipped=${skipped.size} seconds=%.1f".format(seconds))
        } catch (e: CancellationException) {
            if (discardOnStop) {
                log("Cancelled")
                clearFiles(context)
            } else if (raw) {
                log("Stopped while merging raw photos")
            } else if (spec.video != null) {
                // Stopped by Android: a video cannot be continued, so the job starts again.
                log("Stopped at $done of $total; making a video starts again from the beginning")
            } else {
                // Stopped by Android, not by the user: keep a checkpoint to carry on from.
                Native.stackSave(handle, checkpoint.path, note(done, skipped).toString())
                log("Stopped at $done of $total; a checkpoint was kept")
            }
            _state.value = StackState.Idle
            throw e
        } catch (e: Exception) {
            fail(context, e.message ?: e.toString())
        } finally {
            video?.let { discardVideo(context, it) }
            Native.stackFree(handle)
            current = null
        }
    }

    /** Opens [inputs] for the engine, which closes them: a descriptor for each, or -1 and why not. */
    private fun openAll(context: Context, inputs: List<StackInput>): Pair<IntArray, Array<String?>> {
        val errors = arrayOfNulls<String>(inputs.size)
        val fds = IntArray(inputs.size) { i ->
            try {
                val pfd = context.contentResolver.openFileDescriptor(inputs[i].uri, "r")
                if (pfd == null) {
                    errors[i] = context.getString(R.string.could_not_open)
                    -1
                } else pfd.detachFd()
            } catch (e: Exception) {
                errors[i] = e.message ?: e.javaClass.simpleName
                -1
            }
        }
        return fds to errors
    }

    /** Writes the stack in [handle] as the picture asked for and puts it in the gallery; null if it failed. */
    private fun savePicture(context: Context, spec: StackSpec, handle: Long, frames: Int, orientation: Int): Saved? {
        val (extension, mime) = when (spec.format) {
            "dng" -> ".dng" to "image/x-adobe-dng"
            "tiff" -> ".tif" to "image/tiff"
            else -> ".jpg" to "image/jpeg"
        }
        val result = File(dir(context), "result$extension")
        val written = JSONObject(Native.stackWrite(handle, result.path, spec.format, JPEG_QUALITY, orientation))
        if (written.has("error")) {
            fail(context, written.getString("error"))
            return null
        }
        log("Wrote the result in %.1f s".format(written.optDouble("ms") / 1000))
        if (spec.format == "jpeg" && !spec.rawHdr) copyExif(context, spec, frames, result)
        val (uri, name) = saveToGallery(context, result, outputName(spec, frames) + extension, mime)
        return Saved(uri, mime, "Pictures/Timestack/$name")
    }

    /** A video being written straight into the gallery, hidden there until it is finished. */
    private class VideoOutput(
        val uri: Uri,
        val file: ParcelFileDescriptor,
        val writer: VideoWriter,
        val name: String,
        val fps: Int,
    )

    /**
     * Sets up the video encoder and its file for the stack in [handle] (at least one photo in).
     * Returns the video and a note if it has to be smaller than asked.
     */
    private fun startVideo(context: Context, spec: StackSpec, video: VideoSpec, handle: Long, orientation: Int): Pair<VideoOutput, String?> {
        val info = JSONObject(Native.stackInfo(handle))
        val (photoWidth, photoHeight) = info.getInt("width") to info.getInt("height")
        val sizes = listOf(video.shortSide, 1080).distinct().map { side ->
            val size = JSONObject(Native.videoSize(photoWidth, photoHeight, side))
            if (size.has("error")) error(size.getString("error"))
            size.getInt("width") to size.getInt("height")
        }
        val (width, height) = sizes.firstOrNull { (w, h) -> VideoWriter.supports(w, h, video.fps) }
            ?: error(context.getString(R.string.cannot_encode, sizes.first().first, sizes.first().second, video.fps))
        val note = if ((width to height) != sizes.first()) {
            context.getString(R.string.video_smaller, width, height, sizes.first().first, sizes.first().second, video.fps)
        } else null
        val name = outputName(spec, spec.inputs.size, video = true) + ".mp4"
        val uri = newGalleryItem(context, name, "video/mp4", video = true)
        var file: ParcelFileDescriptor? = null
        var writer: VideoWriter? = null
        try {
            file = context.contentResolver.openFileDescriptor(uri, "rw") ?: error(context.getString(R.string.gallery_refused_video))
            writer = VideoWriter.create(file.fileDescriptor, width, height, video.fps, rotationDegrees(orientation))
            val begun = JSONObject(Native.stackVideoStart(handle, width, height, spec.plainVideo))
            if (begun.has("error")) error(begun.getString("error"))
            log("Making a ${width}x$height video at ${video.fps} fps")
            return VideoOutput(uri, file, writer, name, video.fps) to note
        } catch (e: Exception) {
            writer?.close()
            quietly { file?.close() }
            quietly { context.contentResolver.delete(uri, null, null) }
            throw e
        }
    }

    private fun noVideo(context: Context, e: Exception) = context.getString(R.string.no_video, e.message ?: e.toString())

    /** Gives the encoder every video frame waiting in the engine. */
    private fun feed(handle: Long, writer: VideoWriter) {
        repeat(Native.stackVideoWaiting(handle)) { writer.frame { fill(handle, it, again = false) } }
    }

    private fun fill(handle: Long, image: Image, again: Boolean) {
        val p = image.planes
        Native.stackVideoNext(
            handle, p[0].buffer, p[0].rowStride, p[0].pixelStride,
            p[1].buffer, p[2].buffer, p[1].rowStride, p[1].pixelStride, again,
        )?.let { error(it) }
    }

    /** Closes the finished video and shows it in the gallery, as [finalName] if the name changed. */
    private fun publishVideo(context: Context, v: VideoOutput, finalName: String): Saved {
        v.writer.close()
        v.file.close()
        val name = showInGallery(context, v.uri, v.name, finalName.takeIf { it != v.name })
        return Saved(v.uri, "video/mp4", "Movies/Timestack/$name")
    }

    private fun discardVideo(context: Context, v: VideoOutput) {
        v.writer.close()
        quietly { v.file.close() }
        quietly { context.contentResolver.delete(v.uri, null, null) }
    }

    /** An eighth of the phone's memory, from 512 MB to 2 GB: enough on most phones for every core to decode. */
    private fun decodeMemory(context: Context): Long {
        val info = ActivityManager.MemoryInfo()
        context.getSystemService(ActivityManager::class.java)?.getMemoryInfo(info)
        return (info.totalMem / 8).coerceIn(512L shl 20, 2048L shl 20)
    }

    private fun rotationDegrees(orientation: Int) = when (orientation) {
        ExifInterface.ORIENTATION_ROTATE_90 -> 90
        ExifInterface.ORIENTATION_ROTATE_180 -> 180
        ExifInterface.ORIENTATION_ROTATE_270 -> 270
        else -> 0
    }

    private fun makePreview(handle: Long, file: File, orientation: Int, side: Int = PREVIEW_SIDE): Bitmap? {
        if (JSONObject(Native.stackPreview(handle, file.path, side)).has("error")) return null
        val bitmap = BitmapFactory.decodeFile(file.path) ?: return null
        val degrees = rotationDegrees(orientation)
        if (degrees == 0) return bitmap
        return Bitmap.createBitmap(bitmap, 0, 0, bitmap.width, bitmap.height, Matrix().apply { postRotate(degrees.toFloat()) }, true)
    }

    private fun orientationOf(context: Context, uri: Uri): Int = runCatching {
        context.contentResolver.openInputStream(uri)?.use {
            ExifInterface(it).getAttributeInt(ExifInterface.TAG_ORIENTATION, ExifInterface.ORIENTATION_NORMAL)
        }
    }.getOrNull() ?: ExifInterface.ORIENTATION_NORMAL

    /** Camera, lens, settings, time, place and orientation from the first photo. */
    private val copiedTags = listOf(
        ExifInterface.TAG_MAKE,
        ExifInterface.TAG_MODEL,
        ExifInterface.TAG_LENS_MAKE,
        ExifInterface.TAG_LENS_MODEL,
        ExifInterface.TAG_FOCAL_LENGTH,
        ExifInterface.TAG_FOCAL_LENGTH_IN_35MM_FILM,
        ExifInterface.TAG_F_NUMBER,
        ExifInterface.TAG_EXPOSURE_TIME,
        ExifInterface.TAG_PHOTOGRAPHIC_SENSITIVITY,
        ExifInterface.TAG_DATETIME_ORIGINAL,
        ExifInterface.TAG_OFFSET_TIME_ORIGINAL,
        ExifInterface.TAG_ORIENTATION,
        ExifInterface.TAG_GPS_LATITUDE,
        ExifInterface.TAG_GPS_LATITUDE_REF,
        ExifInterface.TAG_GPS_LONGITUDE,
        ExifInterface.TAG_GPS_LONGITUDE_REF,
        ExifInterface.TAG_GPS_ALTITUDE,
        ExifInterface.TAG_GPS_ALTITUDE_REF,
    )

    private fun copyExif(context: Context, spec: StackSpec, frames: Int, file: File) {
        try {
            val source = context.contentResolver.openInputStream(spec.inputs.first().uri)?.use { ExifInterface(it) }
            val target = ExifInterface(file.path)
            if (source != null) {
                for (tag in copiedTags) source.getAttribute(tag)?.let { target.setAttribute(tag, it) }
            }
            if (target.getAttributeInt(ExifInterface.TAG_ORIENTATION, 0) !in 1..8) {
                target.setAttribute(ExifInterface.TAG_ORIENTATION, ExifInterface.ORIENTATION_NORMAL.toString())
            }
            val version = runCatching { context.packageManager.getPackageInfo(context.packageName, 0).versionName }.getOrNull()
            target.setAttribute(ExifInterface.TAG_SOFTWARE, "Timestack ${version ?: ""}".trim())
            target.setAttribute(ExifInterface.TAG_IMAGE_DESCRIPTION, "${context.english().modeTitle(spec.mode)}: a stack of $frames photos")
            target.saveAttributes()
        } catch (e: Exception) {
            log("EXIF not copied: ${e.message}")
        }
    }

    /** The name of the picture, or the [video], without its extension. */
    private fun outputName(spec: StackSpec, frames: Int, video: Boolean = false): String {
        // The first by name: an HDR stack starts from another.
        val first = spec.inputs.minOf { it.name }.substringBeforeLast('.')
        val what = when {
            video && spec.plainVideo -> "timelapse"
            spec.mode == "lighten" -> "trails"
            spec.mode == "mean" -> "average"
            spec.mode == "latest" -> "timelapse"
            spec.mode == "darken" -> "darkest"
            spec.mode == "median" -> "clean"
            else -> spec.mode
        }
        return "${first}_${what}_$frames"
    }

    /** A new gallery item in Pictures/Timestack (or Movies/Timestack for a [video]), hidden until shown. */
    private fun newGalleryItem(context: Context, name: String, mime: String, video: Boolean): Uri {
        val values = ContentValues().apply {
            put(MediaStore.MediaColumns.DISPLAY_NAME, name)
            put(MediaStore.MediaColumns.MIME_TYPE, mime)
            put(MediaStore.MediaColumns.RELATIVE_PATH, (if (video) Environment.DIRECTORY_MOVIES else Environment.DIRECTORY_PICTURES) + "/Timestack")
            put(MediaStore.MediaColumns.IS_PENDING, 1)
        }
        val collection = if (video) {
            MediaStore.Video.Media.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY)
        } else {
            MediaStore.Images.Media.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY)
        }
        return context.contentResolver.insert(collection, values)
            ?: error(context.getString(if (video) R.string.gallery_refused_video else R.string.gallery_refused_picture))
    }

    /**
     * Shows an item made with [newGalleryItem] (named [name]) in the gallery, renamed to [rename] if
     * given and free. Returns its name: Android adds " (1)" to a name already taken.
     */
    private fun showInGallery(context: Context, uri: Uri, name: String, rename: String? = null): String {
        val resolver = context.contentResolver
        val show = ContentValues().apply { put(MediaStore.MediaColumns.IS_PENDING, 0) }
        val renamed = rename != null && runCatching {
            resolver.update(uri, ContentValues(show).apply { put(MediaStore.MediaColumns.DISPLAY_NAME, rename) }, null, null) > 0
        }.getOrDefault(false)
        if (!renamed) resolver.update(uri, show, null, null)
        val saved = resolver.query(uri, arrayOf(MediaStore.MediaColumns.DISPLAY_NAME), null, null, null)?.use {
            if (it.moveToFirst()) it.getString(0) else null
        }
        return saved ?: rename.takeIf { renamed } ?: name
    }

    /** Copies [file] into Pictures/Timestack; returns its URI and name. */
    internal fun saveToGallery(context: Context, file: File, name: String, mime: String): Pair<Uri, String> {
        val resolver = context.contentResolver
        val uri = newGalleryItem(context, name, mime, video = false)
        try {
            val copyStart = SystemClock.elapsedRealtime()
            (resolver.openOutputStream(uri) ?: error(context.getString(R.string.gallery_refused_picture))).use { out ->
                file.inputStream().use { it.copyTo(out, 1 shl 20) }
            }
            val showStart = SystemClock.elapsedRealtime()
            val saved = showInGallery(context, uri, name)
            val end = SystemClock.elapsedRealtime()
            log("Copied to the gallery in %.1f s, shown in %.1f s".format((showStart - copyStart) / 1000.0, (end - showStart) / 1000.0))
            return uri to saved
        } catch (e: Exception) {
            resolver.delete(uri, null, null)
            throw e
        }
    }
}
