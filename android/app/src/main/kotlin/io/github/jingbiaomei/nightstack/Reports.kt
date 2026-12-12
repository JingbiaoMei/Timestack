package io.github.jingbiaomei.nightstack

import android.app.ActivityManager
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.graphics.ImageFormat
import android.hardware.camera2.CameraCharacteristics
import android.hardware.camera2.CameraCharacteristics.REQUEST_AVAILABLE_CAPABILITIES_LOGICAL_MULTI_CAMERA
import android.hardware.camera2.CameraCharacteristics.REQUEST_AVAILABLE_CAPABILITIES_MANUAL_SENSOR
import android.hardware.camera2.CameraCharacteristics.REQUEST_AVAILABLE_CAPABILITIES_RAW
import android.hardware.camera2.CameraCharacteristics.REQUEST_AVAILABLE_CAPABILITIES_ULTRA_HIGH_RESOLUTION_SENSOR
import android.hardware.camera2.CameraManager
import android.os.BatteryManager
import android.os.Build
import android.os.PowerManager
import android.util.Size
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import kotlin.math.roundToInt

internal fun Double.round(places: Int): Double {
    var p = 1.0
    repeat(places) { p *= 10 }
    return (this * p).roundToInt() / p
}

/** The phone: model, chip, cores, memory, Android version. */
fun deviceReport(context: Context): JSONObject {
    val am = context.getSystemService(ActivityManager::class.java)
    val mem = ActivityManager.MemoryInfo().also { am.getMemoryInfo(it) }
    val cores = Runtime.getRuntime().availableProcessors()
    val maxMhz = (0 until cores).mapNotNull { i ->
        runCatching {
            File("/sys/devices/system/cpu/cpu$i/cpufreq/cpuinfo_max_freq").readText().trim().toInt() / 1000
        }.getOrNull()
    }
    return JSONObject()
        .put("manufacturer", Build.MANUFACTURER)
        .put("model", Build.MODEL)
        .put("device", Build.DEVICE)
        .put("soc", "${Build.SOC_MANUFACTURER} ${Build.SOC_MODEL}")
        .put("android", Build.VERSION.RELEASE)
        .put("sdk", Build.VERSION.SDK_INT)
        .put("cores", cores)
        .put("core_max_mhz", JSONArray(maxMhz))
        .put("engine_threads", Native.threads())
        .put("ram_gb", (mem.totalMem / 1e9).round(1))
        .put("available_ram_gb", (mem.availMem / 1e9).round(1))
        .put("app_heap_mb", am.memoryClass)
        .put("app_large_heap_mb", am.largeMemoryClass)
}

private fun facing(value: Int?) = when (value) {
    CameraCharacteristics.LENS_FACING_BACK -> "back"
    CameraCharacteristics.LENS_FACING_FRONT -> "front"
    CameraCharacteristics.LENS_FACING_EXTERNAL -> "external"
    else -> "unknown"
}

private fun hardwareLevel(value: Int?) = when (value) {
    CameraCharacteristics.INFO_SUPPORTED_HARDWARE_LEVEL_LEGACY -> "legacy"
    CameraCharacteristics.INFO_SUPPORTED_HARDWARE_LEVEL_LIMITED -> "limited"
    CameraCharacteristics.INFO_SUPPORTED_HARDWARE_LEVEL_FULL -> "full"
    CameraCharacteristics.INFO_SUPPORTED_HARDWARE_LEVEL_3 -> "level 3"
    CameraCharacteristics.INFO_SUPPORTED_HARDWARE_LEVEL_EXTERNAL -> "external"
    else -> "unknown"
}

private fun Size.text() = "${width}x$height"

private fun Array<Size>?.largest() = this?.maxByOrNull { it.width.toLong() * it.height }

/**
 * What each camera lets other apps do: RAW, the exposure and ISO range, sizes. The longest
 * exposure decides whether shooting inside the app is worth building. No permission is needed.
 */
fun cameraReport(context: Context): JSONArray {
    val cm = context.getSystemService(CameraManager::class.java)
    val out = JSONArray()
    val seen = mutableSetOf<String>()

    fun add(id: String, partOf: String?) {
        if (!seen.add(id)) return
        val c = runCatching { cm.getCameraCharacteristics(id) }.getOrNull() ?: return
        val caps = c.get(CameraCharacteristics.REQUEST_AVAILABLE_CAPABILITIES)?.toSet().orEmpty()
        val map = c.get(CameraCharacteristics.SCALER_STREAM_CONFIGURATION_MAP)
        val mapMax = c.get(CameraCharacteristics.SCALER_STREAM_CONFIGURATION_MAP_MAXIMUM_RESOLUTION)
        val o = JSONObject()
            .put("id", id)
            .put("facing", facing(c.get(CameraCharacteristics.LENS_FACING)))
            .put("hardware_level", hardwareLevel(c.get(CameraCharacteristics.INFO_SUPPORTED_HARDWARE_LEVEL)))
            .put("raw", REQUEST_AVAILABLE_CAPABILITIES_RAW in caps)
            .put("manual_sensor", REQUEST_AVAILABLE_CAPABILITIES_MANUAL_SENSOR in caps)
            .put("logical_multi_camera", REQUEST_AVAILABLE_CAPABILITIES_LOGICAL_MULTI_CAMERA in caps)
            .put("ultra_high_resolution", REQUEST_AVAILABLE_CAPABILITIES_ULTRA_HIGH_RESOLUTION_SENSOR in caps)
        partOf?.let { o.put("part_of", it) }
        c.get(CameraCharacteristics.SENSOR_INFO_EXPOSURE_TIME_RANGE)?.let {
            o.put("exposure_min_s", it.lower / 1e9).put("exposure_max_s", it.upper / 1e9)
        }
        c.get(CameraCharacteristics.SENSOR_INFO_SENSITIVITY_RANGE)?.let {
            o.put("iso_min", it.lower).put("iso_max", it.upper)
        }
        c.get(CameraCharacteristics.SENSOR_MAX_ANALOG_SENSITIVITY)?.let { o.put("iso_max_analog", it) }
        c.get(CameraCharacteristics.SENSOR_INFO_PIXEL_ARRAY_SIZE)?.let { o.put("pixel_array", it.text()) }
        c.get(CameraCharacteristics.SENSOR_INFO_PIXEL_ARRAY_SIZE_MAXIMUM_RESOLUTION)?.let {
            o.put("pixel_array_max_resolution", it.text())
        }
        map?.getOutputSizes(ImageFormat.RAW_SENSOR).largest()?.let { o.put("raw_size", it.text()) }
        mapMax?.getOutputSizes(ImageFormat.RAW_SENSOR).largest()?.let { o.put("raw_size_max_resolution", it.text()) }
        map?.getOutputSizes(ImageFormat.JPEG).largest()?.let { o.put("jpeg_size", it.text()) }
        c.get(CameraCharacteristics.LENS_INFO_AVAILABLE_FOCAL_LENGTHS)?.let { f ->
            o.put("focal_mm", JSONArray(f.map { it.toDouble().round(2) }))
        }
        c.get(CameraCharacteristics.LENS_INFO_AVAILABLE_APERTURES)?.let { a ->
            o.put("apertures", JSONArray(a.map { it.toDouble().round(2) }))
        }
        c.get(CameraCharacteristics.SENSOR_INFO_PHYSICAL_SIZE)?.let {
            o.put("sensor_mm", "%.2fx%.2f".format(it.width, it.height))
        }
        out.put(o)
        if (REQUEST_AVAILABLE_CAPABILITIES_LOGICAL_MULTI_CAMERA in caps) {
            c.physicalCameraIds.forEach { add(it, id) }
        }
    }

    runCatching { cm.cameraIdList }.getOrDefault(emptyArray()).forEach { add(it, null) }
    return out
}

private val thermalNames = listOf("none", "light", "moderate", "severe", "critical", "emergency", "shutdown")

/** Thermal status, thermal headroom (1.0 = about to throttle hard) and battery state. */
fun thermalReport(context: Context): JSONObject {
    val pm = context.getSystemService(PowerManager::class.java)
    val battery = context.registerReceiver(null, IntentFilter(Intent.ACTION_BATTERY_CHANGED))
    val o = JSONObject().put("thermal", thermalNames.getOrElse(pm.currentThermalStatus) { "unknown" })
    val headroom = pm.getThermalHeadroom(10)
    if (!headroom.isNaN()) o.put("headroom", headroom.toDouble().round(2))
    battery?.getIntExtra(BatteryManager.EXTRA_TEMPERATURE, Int.MIN_VALUE)?.takeIf { it != Int.MIN_VALUE }?.let {
        o.put("battery_c", it / 10.0)
    }
    battery?.let {
        val level = it.getIntExtra(BatteryManager.EXTRA_LEVEL, -1)
        val scale = it.getIntExtra(BatteryManager.EXTRA_SCALE, -1)
        if (level >= 0 && scale > 0) o.put("battery_percent", level * 100 / scale)
    }
    return o
}
