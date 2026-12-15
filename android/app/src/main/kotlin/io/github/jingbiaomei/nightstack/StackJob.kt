package io.github.jingbiaomei.nightstack

import android.content.ContentValues
import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Matrix
import android.net.Uri
import android.os.Environment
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
 * What to stack and how. It is saved as JSON before the job starts, so a job stopped part way
 * (the app closed by Android, the phone restarted) can carry on from its last checkpoint.
 *
 * [grants] are the folder or file permissions taken for [inputs], released when no longer needed.
 */
data class StackSpec(
    val mode: String,
    val cometLength: Float,
    val format: String,
    val inputs: List<StackInput>,
    val grants: List<Uri> = emptyList(),
) {
    fun toJson(): JSONObject = JSONObject()
        .put("mode", mode)
        .put("comet_length", cometLength.toDouble())
        .put("format", format)
        .put("inputs", JSONArray(inputs.map { JSONObject().put("uri", it.uri.toString()).put("name", it.name) }))
        .put("grants", JSONArray(grants.map { it.toString() }))

    companion object {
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
            )
        }
    }
}

data class Skipped(val name: String, val reason: String)

sealed interface StackState {
    data object Idle : StackState

    data class Running(
        val done: Int,
        val total: Int,
        val framesPerSecond: Double,
        val preview: Bitmap?,
        val skipped: Int,
        val saving: Boolean = false,
    ) : StackState

    data class Finished(
        val uri: Uri,
        val mime: String,
        val location: String,
        val frames: Int,
        val skipped: List<Skipped>,
        val seconds: Double,
        val preview: Bitmap?,
    ) : StackState

    data class Failed(val message: String) : StackState
}

/**
 * The stacking job. [StackService] runs it in the background; the screen watches [state].
 * Only one job runs at a time.
 */
object StackJob {
    const val TAG = "NightStack"
    private const val CHECKPOINT_EVERY_MS = 30_000L
    private const val PREVIEW_EVERY_MS = 1_500L
    private const val PREVIEW_SIDE = 1600
    private const val JPEG_QUALITY = 95

    private val _state = MutableStateFlow<StackState>(StackState.Idle)
    val state: StateFlow<StackState> = _state.asStateFlow()

    @Volatile private var current: Job? = null
    @Volatile private var discardOnStop = false

    private fun dir(context: Context) = File(context.filesDir, "stack").apply { mkdirs() }
    private fun specFile(context: Context) = File(dir(context), "job.json")
    private fun checkpointFile(context: Context) = File(dir(context), "job.checkpoint")

    /** Saves [spec] and starts the stacking service. Any unfinished job is discarded. */
    fun start(context: Context, spec: StackSpec) {
        clearFiles(context, keep = spec.grants.toSet())
        specFile(context).writeText(spec.toJson().toString())
        _state.value = StackState.Running(0, spec.inputs.size, 0.0, null, 0)
        StackService.start(context)
    }

    /** Carries on with the unfinished job. */
    fun resume(context: Context) = StackService.start(context)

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

    /** Back to choosing photos after a result or an error. */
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

    private fun readSpec(context: Context): StackSpec? =
        runCatching { StackSpec.fromJson(JSONObject(specFile(context).readText())) }.getOrNull()

    private fun clearFiles(context: Context, keep: Set<Uri> = emptySet()) {
        readSpec(context)?.grants?.filter { it !in keep }?.forEach {
            quietly { context.contentResolver.releasePersistableUriPermission(it, Intent.FLAG_GRANT_READ_URI_PERMISSION) }
        }
        dir(context).listFiles()?.forEach { it.delete() }
    }

    private fun log(message: String) = Log.i(TAG, message)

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
     * throw the job away.
     */
    suspend fun run(context: Context, onProgress: (done: Int, total: Int) -> Unit) {
        val spec = readSpec(context)
        if (spec == null || spec.inputs.isEmpty()) {
            _state.value = StackState.Failed("There is nothing to stack.")
            return
        }
        discardOnStop = false
        val total = spec.inputs.size
        val checkpoint = checkpointFile(context)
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
            handle = Native.stackNew(spec.mode, spec.cometLength)
            if (handle == 0L) {
                fail(context, "Unknown stacking mode ${spec.mode}.")
                return
            }
            log("Stacking $total photos: ${spec.mode}")
        }

        val started = SystemClock.elapsedRealtime()
        val startDone = done
        val orientation = orientationOf(context, spec.inputs.first().uri)
        val previewFile = File(dir(context), "preview.jpg")
        var preview: Bitmap? = null
        try {
            var lastPreview = 0L
            var lastCheckpoint = started
            var loggedTenths = done * 10 / total
            _state.value = StackState.Running(done, total, 0.0, null, skipped.size)
            while (done < total) {
                currentCoroutineContext().ensureActive()
                val batchSize = JSONObject(Native.stackInfo(handle)).optInt("batch", 1).coerceAtLeast(1)
                val batch = spec.inputs.subList(done, minOf(total, done + batchSize))
                val openErrors = arrayOfNulls<String>(batch.size)
                val fds = IntArray(batch.size) { i ->
                    try {
                        val pfd = context.contentResolver.openFileDescriptor(batch[i].uri, "r")
                        if (pfd == null) {
                            openErrors[i] = "it could not be opened"
                            -1
                        } else pfd.detachFd()
                    } catch (e: Exception) {
                        openErrors[i] = e.message ?: e.javaClass.simpleName
                        -1
                    }
                }
                val added = JSONObject(Native.stackAdd(handle, fds))
                if (added.has("error")) {
                    fail(context, added.getString("error"))
                    return
                }
                val errors = added.optJSONArray("errors")
                batch.forEachIndexed { i, input ->
                    val reason = openErrors[i] ?: errors?.takeUnless { it.isNull(i) }?.optString(i)
                    if (reason != null) {
                        skipped += Skipped(input.name, reason)
                        log("Skipped ${input.name}: $reason")
                    }
                }
                done += batch.size

                val now = SystemClock.elapsedRealtime()
                val rate = (done - startDone) * 1000.0 / (now - started).coerceAtLeast(1)
                if (now - lastPreview >= PREVIEW_EVERY_MS || done == total) {
                    preview = makePreview(handle, previewFile, orientation) ?: preview
                    lastPreview = SystemClock.elapsedRealtime()
                }
                if (now - lastCheckpoint >= CHECKPOINT_EVERY_MS && done < total) {
                    val saved = JSONObject(Native.stackSave(handle, checkpoint.path, note(done, skipped).toString()))
                    if (saved.has("error")) log("Checkpoint: ${saved.getString("error")}")
                    lastCheckpoint = SystemClock.elapsedRealtime()
                }
                _state.value = StackState.Running(done, total, rate, preview, skipped.size)
                onProgress(done, total)
                if (done * 10 / total > loggedTenths) {
                    loggedTenths = done * 10 / total
                    log("$done of $total, %.1f photos/s".format(rate))
                }
            }

            val frames = JSONObject(Native.stackInfo(handle)).optInt("frames")
            if (frames == 0) {
                fail(context, "None of the photos could be stacked" + (skipped.firstOrNull()?.let { ". ${it.name}: ${it.reason}" } ?: "."))
                return
            }
            _state.value = StackState.Running(done, total, 0.0, preview, skipped.size, saving = true)
            val tiff = spec.format == "tiff"
            val result = File(dir(context), if (tiff) "result.tif" else "result.jpg")
            val written = JSONObject(Native.stackWrite(handle, result.path, if (tiff) "tiff" else "jpeg", JPEG_QUALITY, orientation))
            if (written.has("error")) {
                fail(context, written.getString("error"))
                return
            }
            log("Wrote the result in %.1f s".format(written.optDouble("ms") / 1000))
            if (!tiff) copyExif(context, spec, frames, result)
            val mime = if (tiff) "image/tiff" else "image/jpeg"
            val copyStart = SystemClock.elapsedRealtime()
            val (uri, name) = saveToGallery(context, result, outputName(spec, frames) + if (tiff) ".tif" else ".jpg", mime)
            log("Added to the gallery in %.1f s".format((SystemClock.elapsedRealtime() - copyStart) / 1000.0))
            val seconds = (SystemClock.elapsedRealtime() - started) / 1000.0
            dir(context).listFiles()?.forEach { it.delete() }
            _state.value = StackState.Finished(uri, mime, "Pictures/NightStack/$name", frames, skipped.toList(), seconds, preview)
            log("DONE frames=$frames skipped=${skipped.size} seconds=%.1f uri=$uri name=$name".format(seconds))
        } catch (e: CancellationException) {
            if (discardOnStop) {
                log("Cancelled")
                clearFiles(context)
                _state.value = StackState.Idle
            } else {
                // Stopped by Android, not by the user: keep a checkpoint to carry on from.
                Native.stackSave(handle, checkpoint.path, note(done, skipped).toString())
                log("Stopped at $done of $total; a checkpoint was kept")
                _state.value = StackState.Idle
            }
            throw e
        } catch (e: Exception) {
            fail(context, e.message ?: e.toString())
        } finally {
            Native.stackFree(handle)
            current = null
        }
    }

    private fun makePreview(handle: Long, file: File, orientation: Int): Bitmap? {
        if (JSONObject(Native.stackPreview(handle, file.path, PREVIEW_SIDE)).has("error")) return null
        val bitmap = BitmapFactory.decodeFile(file.path) ?: return null
        val degrees = when (orientation) {
            ExifInterface.ORIENTATION_ROTATE_90 -> 90f
            ExifInterface.ORIENTATION_ROTATE_180 -> 180f
            ExifInterface.ORIENTATION_ROTATE_270 -> 270f
            else -> return bitmap
        }
        return Bitmap.createBitmap(bitmap, 0, 0, bitmap.width, bitmap.height, Matrix().apply { postRotate(degrees) }, true)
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
            target.setAttribute(ExifInterface.TAG_SOFTWARE, "NightStack ${version ?: ""}".trim())
            target.setAttribute(ExifInterface.TAG_IMAGE_DESCRIPTION, "${modeTitle(spec.mode)} from $frames photos")
            target.saveAttributes()
        } catch (e: Exception) {
            log("EXIF not copied: ${e.message}")
        }
    }

    fun modeTitle(mode: String) = when (mode) {
        "lighten" -> "Star trails"
        "comet" -> "Comet trails"
        "mean" -> "Mean"
        else -> mode
    }

    private fun outputName(spec: StackSpec, frames: Int): String {
        val first = spec.inputs.first().name.substringBeforeLast('.')
        val what = when (spec.mode) {
            "lighten" -> "startrails"
            else -> spec.mode
        }
        return "${first}_${what}_$frames"
    }

    /** Adds [file] to Pictures/NightStack; returns its URI and name (Android adds " (1)" if taken). */
    private fun saveToGallery(context: Context, file: File, name: String, mime: String): Pair<Uri, String> {
        val resolver = context.contentResolver
        val values = ContentValues().apply {
            put(MediaStore.MediaColumns.DISPLAY_NAME, name)
            put(MediaStore.MediaColumns.MIME_TYPE, mime)
            put(MediaStore.MediaColumns.RELATIVE_PATH, Environment.DIRECTORY_PICTURES + "/NightStack")
            put(MediaStore.MediaColumns.IS_PENDING, 1)
        }
        val collection = MediaStore.Images.Media.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY)
        val uri = resolver.insert(collection, values) ?: error("The photo could not be added to the gallery.")
        try {
            (resolver.openOutputStream(uri) ?: error("The gallery would not take the photo.")).use { out ->
                file.inputStream().use { it.copyTo(out, 1 shl 20) }
            }
            resolver.update(uri, ContentValues().apply { put(MediaStore.MediaColumns.IS_PENDING, 0) }, null, null)
        } catch (e: Exception) {
            resolver.delete(uri, null, null)
            throw e
        }
        val saved = resolver.query(uri, arrayOf(MediaStore.MediaColumns.DISPLAY_NAME), null, null, null)?.use {
            if (it.moveToFirst()) it.getString(0) else null
        }
        return uri to (saved ?: name)
    }
}
