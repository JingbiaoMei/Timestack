package io.github.jingbiaomei.nightstack

import android.app.Application
import android.graphics.ImageDecoder
import android.net.Uri
import android.os.SystemClock
import android.provider.OpenableColumns
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.text.SimpleDateFormat
import java.time.Instant
import java.util.Date
import java.util.Locale

class TestFile(val uri: Uri, val name: String, val sizeMb: Double)

/** Runs the step 0 measurements and keeps their report. */
class TestViewModel(app: Application) : AndroidViewModel(app) {
    private val context get() = getApplication<Application>()

    var device by mutableStateOf<JSONObject?>(null)
        private set
    var cameras by mutableStateOf<JSONArray?>(null)
        private set
    var loadError by mutableStateOf<String?>(null)
        private set
    val files = mutableStateListOf<TestFile>()
    val lines = mutableStateListOf<String>()
    var running by mutableStateOf(false)
        private set
    var status by mutableStateOf("")
        private set
    var savedTo by mutableStateOf<String?>(null)
        private set
    var hasResults by mutableStateOf(false)
        private set

    private var report = JSONObject()
    private var job: Job? = null

    init {
        viewModelScope.launch(Dispatchers.Default) {
            val d = runCatching { deviceReport(context) }
            val c = runCatching { cameraReport(context) }
            withContext(Dispatchers.Main) {
                device = d.getOrNull()
                cameras = c.getOrNull()
                loadError = (d.exceptionOrNull() ?: c.exceptionOrNull())?.toString()
            }
        }
    }

    fun addFiles(uris: List<Uri>) {
        for (uri in uris) {
            if (files.any { it.uri == uri }) continue
            var name = uri.lastPathSegment ?: "file"
            var size = 0L
            context.contentResolver.query(
                uri, arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE), null, null, null,
            )?.use { c ->
                if (c.moveToFirst()) {
                    name = c.getString(0) ?: name
                    size = c.getLong(1)
                }
            }
            files += TestFile(uri, name, size / 1e6)
        }
    }

    fun clearFiles() = files.clear()

    fun reportText(): String = report.toString(2)

    fun stop() {
        job?.cancel()
    }

    /** Compute, storage, then each file with the engine and with Android's decoder. */
    fun runTests() = launchRun {
        newReport()
        step("Compute: 61 MP frames (about a minute)...") {
            val v = JSONObject(Native.benchCompute())
            report.put("compute", v)
            say(computeLine(v))
        }
        step("Storage: writing and reading 1 GB...") {
            val v = JSONObject(Native.benchStorage(context.cacheDir.absolutePath, 1024))
            report.put("storage", v)
            say(storageLine(v))
        }
        val results = JSONArray()
        report.put("files", results)
        for (f in files.toList()) {
            step("${f.name}...") {
                val engine = runCatching {
                    val fd = context.contentResolver.openFileDescriptor(f.uri, "r")!!.detachFd()
                    JSONObject(Native.benchFile(fd))
                }.getOrElse { JSONObject().put("error", it.toString()) }
                val o = JSONObject()
                    .put("file", f.name)
                    .put("size_mb", f.sizeMb.round(1))
                    .put("engine", engine)
                    .put("android", androidDecode(f.uri))
                results.put(o)
                say(fileLine(o))
            }
        }
        report.put("thermal_after", thermalReport(context))
    }

    /** One 61 MP warp after another for [seconds], noting speed and temperature every 10 s. */
    fun runHeat(seconds: Int = 300) = launchRun {
        if (report.length() == 0) newReport()
        say("Heat test: one 61 MP alignment warp after another for ${seconds / 60} minutes.")
        val windows = JSONArray()
        report.put("heat", JSONObject().put("seconds", seconds).put("windows", windows))
        windows.put(thermalReport(context).put("t_s", 0))
        Native.heatStart()
        try {
            val start = SystemClock.elapsedRealtime()
            var windowStart = start
            val steps = mutableListOf<Double>()
            while (isActive && SystemClock.elapsedRealtime() - start < seconds * 1000L) {
                val ms = Native.heatStep()
                check(ms >= 0) { "the heat test did not start (not enough memory?)" }
                steps += ms
                val now = SystemClock.elapsedRealtime()
                if (now - windowStart >= 10_000) {
                    val w = thermalReport(context)
                        .put("t_s", (now - start) / 1000)
                        .put("step_ms", steps.average().round(1))
                        .put("steps", steps.size)
                    windows.put(w)
                    say(heatLine(w))
                    steps.clear()
                    windowStart = now
                    setStatus("Heat test: ${(now - start) / 1000} of $seconds s")
                }
            }
            val timed = (0 until windows.length()).map { windows.getJSONObject(it) }.filter { it.has("step_ms") }
            if (timed.size >= 2) {
                val first = timed.first().getDouble("step_ms")
                val last = timed.last().getDouble("step_ms")
                report.getJSONObject("heat").put("slowdown_percent", ((last / first - 1) * 100).round(0))
                say("Speed at the end vs the start: ${"%+.0f".format((last / first - 1) * 100)} % time per step.")
            }
            report.getJSONObject("heat").put("completed", isActive)
        } finally {
            Native.heatStop()
        }
    }

    private fun launchRun(block: suspend CoroutineScope.() -> Unit) {
        if (running) return
        running = true
        job = viewModelScope.launch(Dispatchers.Default) {
            try {
                block()
            } catch (e: Throwable) {
                if (isActive) say("Stopped by an error: $e")
            } finally {
                withContext(Dispatchers.Main) { finishRun() }
            }
        }
    }

    private fun finishRun() {
        if (report.length() > 0) {
            runCatching {
                val stamp = SimpleDateFormat("yyyyMMdd-HHmmss", Locale.ROOT).format(Date())
                val dir = context.getExternalFilesDir(null) ?: context.filesDir
                val file = File(dir, "nightstack-results-$stamp.json")
                file.writeText(report.toString(2))
                savedTo = file.absolutePath
            }
            hasResults = true
        }
        status = ""
        running = false
    }

    private fun newReport() {
        val version = runCatching {
            context.packageManager.getPackageInfo(context.packageName, 0).versionName
        }.getOrNull()
        report = JSONObject()
            .put("app", "NightStack test app")
            .put("app_version", version)
            .put("engine_version", Native.version())
            .put("created", Instant.now().toString())
            .put("device", device ?: deviceReport(context))
            .put("cameras", cameras ?: cameraReport(context))
            .put("thermal_before", thermalReport(context))
        lines.clear()
    }

    private suspend fun CoroutineScope.step(label: String, block: suspend () -> Unit) {
        ensureActive()
        setStatus(label)
        block()
    }

    private suspend fun setStatus(text: String) = withContext(Dispatchers.Main) { status = text }

    private suspend fun say(line: String) = withContext(Dispatchers.Main) { lines += line }

    private fun androidDecode(uri: Uri): JSONObject = try {
        val times = mutableListOf<Double>()
        var w = 0
        var h = 0
        repeat(3) {
            val t0 = SystemClock.elapsedRealtimeNanos()
            val bmp = ImageDecoder.decodeBitmap(ImageDecoder.createSource(context.contentResolver, uri)) { d, _, _ ->
                d.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
            }
            times += (SystemClock.elapsedRealtimeNanos() - t0) / 1e6
            w = bmp.width
            h = bmp.height
            bmp.recycle()
        }
        JSONObject().put("decoder", "ImageDecoder").put("width", w).put("height", h)
            .put("decode_ms", times.sorted()[1].round(1))
    } catch (e: Throwable) {
        JSONObject().put("error", "${e.javaClass.simpleName}: ${e.message.orEmpty()}")
    }
}

private fun JSONObject.ms(key: String) = if (has(key) && !isNull(key)) "%.0f ms".format(getDouble(key)) else "-"

private fun computeLine(v: JSONObject): String =
    if (v.has("error")) "Compute: ${v.getString("error")}"
    else "61 MP frame: alignment warp ${v.ms("warp_ms")} · lighten blend ${v.ms("lighten_blend_ms")} · " +
        "20-frame sigma-clipped mean %.1f s".format(v.getJSONObject("sigma_clip").getDouble("full_frame_ms") / 1000)

private fun storageLine(v: JSONObject): String =
    if (v.has("error")) "Storage: ${v.getString("error")}"
    else "Storage: write ${v.optInt("write_mb_s")} MB/s · read ${v.optInt("read_mb_s")} MB/s"

private fun fileLine(o: JSONObject): String {
    val name = o.getString("file")
    val e = o.getJSONObject("engine")
    val a = o.getJSONObject("android")
    val android = if (a.has("error")) "Android can't decode it" else "Android ${a.ms("decode_ms")}"
    if (e.has("error")) return "$name: engine: ${e.getString("error")} · $android"
    val mp = e.optDouble("megapixels")
    return when (e.optString("kind")) {
        "jpeg" -> {
            val t = e.getJSONObject("star_trails")
            "$name: $mp MP JPEG · engine ${e.ms("decode_ms")}, $android · star trails " +
                "%.1f frames/s (300 frames in %.1f min)".format(t.getDouble("frames_per_s"), t.getDouble("minutes_for_300_frames"))
        }
        "raw" -> {
            val p = e.getJSONObject("parallel")
            "$name: ${e.optString("camera")} raw, $mp MP · decode ${e.ms("decode_ms")} · demosaic ${e.ms("demosaic_ms")} · " +
                "${p.getInt("frames")} at once %.1f frames/s · $android".format(p.getDouble("frames_per_s"))
        }
        else -> "$name: $android"
    }
}

private fun heatLine(w: JSONObject): String {
    val t = w.getInt("t_s")
    val battery = if (w.has("battery_c")) " · battery %.1f °C".format(w.getDouble("battery_c")) else ""
    return "%d:%02d warp %.0f ms · thermal %s%s".format(t / 60, t % 60, w.getDouble("step_ms"), w.getString("thermal"), battery)
}
