package io.github.jingbiaomei.timestack

import android.graphics.BitmapFactory
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.systemBarsPadding
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Slider
import androidx.compose.material3.SliderState
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject
import java.io.File

private class Stroke(val sky: Boolean, val radius: Float) {
    val points = mutableStateListOf<Offset>()

    fun json(): JSONObject = JSONObject()
        .put("sky", sky)
        .put("radius", radius.toDouble())
        .put("points", JSONArray(points.map { JSONArray(listOf(it.x.toDouble(), it.y.toDouble())) }))
}

private fun readStrokes(file: File): List<Stroke> {
    if (!file.isFile) return emptyList()
    val list = JSONArray(file.readText())
    return List(list.length()) { i ->
        val s = list.getJSONObject(i)
        val source = s.getJSONArray("points")
        Stroke(s.getBoolean("sky"), s.getDouble("radius").toFloat()).apply {
            repeat(source.length()) {
                val p = source.getJSONArray(it)
                this.points.add(Offset(p.getDouble(0).toFloat(), p.getDouble(1).toFloat()))
            }
        }
    }
}

@Composable
internal fun NightControls(nav: Navigator, entry: HistoryEntry) {
    val context = LocalContext.current
    val folder = nightFolder(context, entry.id)
    var editing by remember(entry.id) { mutableStateOf(false) }
    if (entry.nightWarning != null) {
        Text(stringResource(nightWarning(entry.nightWarning)), color = MaterialTheme.colorScheme.tertiary)
    } else if (File(folder, "overlay.jpg").isFile && File(folder, "sky").isFile) {
        OutlinedButton(onClick = { editing = true }) { Text(stringResource(R.string.night_edit)) }
    }
    if (editing) {
        androidx.compose.ui.window.Dialog(
            onDismissRequest = {},
            properties = androidx.compose.ui.window.DialogProperties(usePlatformDefaultWidth = false),
        ) {
            SkyBrush(entry, { editing = false }) {
                editing = false
                nav.replace(Screen.Viewer(it.id))
            }
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun SkyBrush(entry: HistoryEntry, close: () -> Unit, saved: (HistoryEntry) -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var image by remember { mutableStateOf<androidx.compose.ui.graphics.ImageBitmap?>(null) }
    val strokes = remember { mutableStateListOf<Stroke>() }
    var sky by remember { mutableStateOf(true) }
    val slider = remember { SliderState(0.012f, 0, 0.0005f..0.06f) }
    var busy by remember { mutableStateOf(false) }
    var message by remember { mutableStateOf<String?>(null) }
    BackHandler { if (!busy) close() }
    LaunchedEffect(entry.id) {
        val folder = nightFolder(context, entry.id)
        val (bitmap, previous) = withContext(Dispatchers.IO) {
            BitmapFactory.decodeFile(File(folder, "overlay.jpg").path) to
                runCatching { readStrokes(File(folder, "strokes.json")) }.getOrDefault(emptyList())
        }
        strokes.addAll(previous)
        image = bitmap?.asImageBitmap()
        if (bitmap == null) message = context.getString(R.string.cannot_show)
    }
    Surface(Modifier.fillMaxSize()) {
        Column(Modifier.fillMaxSize().systemBarsPadding().padding(12.dp)) {
            Text(stringResource(R.string.night_hint))
            Box(Modifier.weight(1f).fillMaxWidth(), contentAlignment = Alignment.Center) {
                val overlay = image
                if (overlay != null) {
                    Box(Modifier.aspectRatio(overlay.width.toFloat() / overlay.height)) {
                        Image(overlay, null, Modifier.fillMaxSize())
                        Canvas(Modifier.fillMaxSize().pointerInput(sky, busy) {
                            if (busy) return@pointerInput
                            awaitEachGesture {
                                val first = awaitFirstDown()
                                first.consume()
                                val stroke = Stroke(sky, slider.value)
                                strokes.add(stroke)
                                fun add(p: Offset) {
                                    stroke.points.add(Offset((p.x / size.width).coerceIn(0f, 1f), (p.y / size.height).coerceIn(0f, 1f)))
                                }
                                add(first.position)
                                while (true) {
                                    val change = awaitPointerEvent().changes.firstOrNull { it.id == first.id } ?: break
                                    if (!change.pressed) break
                                    add(change.position)
                                    change.consume()
                                }
                            }
                        }) {
                            clipRect {
                                for (stroke in strokes) {
                                    val tint = if (stroke.sky) Color(0xB3249FFF) else Color(0xB3F09F36)
                                    val r = stroke.radius * size.maxDimension
                                    var last: Offset? = null
                                    for (p in stroke.points) {
                                        val at = Offset(p.x * size.width, p.y * size.height)
                                        val from = last
                                        if (from == null) drawCircle(tint, r, at)
                                        else drawLine(tint, from, at, 2 * r, StrokeCap.Round)
                                        last = at
                                    }
                                }
                            }
                        }
                    }
                }
                if (busy || (overlay == null && message == null)) CircularProgressIndicator()
            }
            message?.let { Text(it, color = MaterialTheme.colorScheme.error) }
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(stringResource(R.string.night_brush))
                Slider(slider, onValueChange = { slider.value = it }, modifier = Modifier.weight(1f))
            }
            FlowRow(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                if (sky) Button(onClick = {}) { Text(stringResource(R.string.night_sky)) }
                else OutlinedButton(onClick = { sky = true }) { Text(stringResource(R.string.night_sky)) }
                if (!sky) Button(onClick = {}) { Text(stringResource(R.string.night_ground)) }
                else OutlinedButton(onClick = { sky = false }) { Text(stringResource(R.string.night_ground)) }
                TextButton(enabled = strokes.isNotEmpty() && !busy, onClick = { strokes.removeAt(strokes.lastIndex) }) {
                    Text(stringResource(R.string.night_undo))
                }
            }
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                TextButton(enabled = !busy, onClick = close) { Text(stringResource(R.string.cancel)) }
                Button(enabled = !busy && image != null, onClick = {
                    busy = true
                    val edits = JSONArray(strokes.map { it.json() }).toString()
                    scope.launch {
                        try {
                            saved(withContext(Dispatchers.IO) { saveNightCopy(context, entry, edits) })
                        } catch (e: Exception) {
                            busy = false
                            message = e.message ?: context.getString(R.string.could_not_open)
                        }
                    }
                }) { Text(stringResource(R.string.night_save)) }
            }
        }
    }
}
