package io.github.jingbiaomei.nightstack

import android.content.Context
import android.content.Intent
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.unit.dp
import androidx.lifecycle.viewmodel.compose.viewModel
import org.json.JSONArray
import org.json.JSONObject
import kotlin.math.roundToInt

@Composable
fun TestScreen(vm: TestViewModel = viewModel()) {
    val context = LocalContext.current
    val view = LocalView.current
    // Keep the screen on while measuring, so the phone does not pause the app.
    DisposableEffect(vm.running) {
        view.keepScreenOn = vm.running
        onDispose { view.keepScreenOn = false }
    }
    val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) {
        vm.addFiles(it)
    }

    Scaffold { padding ->
        LazyColumn(
            modifier = Modifier.fillMaxSize().padding(padding),
            contentPadding = PaddingValues(16.dp),
            verticalArrangement = Arrangement.spacedBy(16.dp),
        ) {
            item {
                Text("NightStack test app", style = MaterialTheme.typography.headlineSmall)
                Text(
                    "Measures what this phone can do for stacking. Nothing leaves the phone " +
                        "unless you share the results.",
                    style = MaterialTheme.typography.bodyMedium,
                )
            }
            item { Section("This phone") { DeviceSummary(vm.device, vm.loadError) } }
            item { Section("Cameras: what other apps may use") { CameraSummary(vm.cameras) } }
            item {
                Section("Test files") {
                    Text(
                        "Add a Sony JPEG and ARW (copied with a card reader), and a photo and a " +
                            "RAW (DNG) from this phone's camera. The files are only read.",
                        style = MaterialTheme.typography.bodySmall,
                    )
                    vm.files.forEach { Text("${it.name}  (%.1f MB)".format(it.sizeMb)) }
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        OutlinedButton(enabled = !vm.running, onClick = { picker.launch(arrayOf("*/*")) }) {
                            Text("Add files")
                        }
                        if (vm.files.isNotEmpty()) {
                            TextButton(enabled = !vm.running, onClick = vm::clearFiles) { Text("Clear") }
                        }
                    }
                }
            }
            item { Controls(vm, onShare = { share(context, vm.reportText()) }) }
            if (vm.lines.isNotEmpty()) {
                item {
                    Section("Results") {
                        vm.lines.forEach { Text(it, style = MaterialTheme.typography.bodySmall) }
                    }
                }
            }
        }
    }
}

@Composable
private fun Section(title: String, content: @Composable () -> Unit) {
    Card(modifier = Modifier.fillMaxWidth()) {
        Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Text(title, style = MaterialTheme.typography.titleMedium)
            content()
        }
    }
}

@Composable
private fun DeviceSummary(d: JSONObject?, error: String?) {
    if (d == null) {
        Text(error ?: "Reading...")
        return
    }
    val mhz = d.optJSONArray("core_max_mhz")?.let { a -> (0 until a.length()).maxOfOrNull { a.getInt(it) } }
    Text("${d.optString("manufacturer")} ${d.optString("model")} · Android ${d.optString("android")}")
    Text("Chip ${d.optString("soc")} · ${d.optInt("cores")} cores" + (mhz?.let { " up to $it MHz" } ?: ""))
    Text("Memory ${d.optDouble("ram_gb")} GB")
}

private fun exposure(seconds: Double): String =
    if (seconds >= 1) "%.1f s".format(seconds) else "1/${(1 / seconds).roundToInt()} s"

@Composable
private fun CameraSummary(cameras: JSONArray?) {
    if (cameras == null) {
        Text("Reading...")
        return
    }
    if (cameras.length() == 0) Text("No cameras reported.")
    for (i in 0 until cameras.length()) {
        val c = cameras.getJSONObject(i)
        val where = c.optString("facing") + (if (c.has("part_of")) ", part of ${c.getString("part_of")}" else "")
        val focal = c.optJSONArray("focal_mm")?.let { if (it.length() > 0) "${it.getDouble(0)} mm · " else "" } ?: ""
        val exp = if (c.has("exposure_max_s")) "longest exposure ${exposure(c.getDouble("exposure_max_s"))}" else "exposure range unknown"
        val iso = if (c.has("iso_max")) " · ISO ${c.getInt("iso_min")}-${c.getInt("iso_max")}" else ""
        Text("Camera ${c.getString("id")} ($where): $focal${if (c.optBoolean("raw")) "RAW" else "no RAW"} · $exp$iso")
    }
}

@Composable
private fun Controls(vm: TestViewModel, onShare: () -> Unit) {
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            Button(enabled = !vm.running, onClick = vm::runTests) { Text("Run tests") }
            OutlinedButton(enabled = !vm.running, onClick = { vm.runHeat() }) { Text("Heat test (5 min)") }
            if (vm.running) TextButton(onClick = vm::stop) { Text("Stop") }
        }
        if (vm.running) {
            LinearProgressIndicator(Modifier.fillMaxWidth())
            Text(vm.status, style = MaterialTheme.typography.bodySmall)
        }
        if (vm.hasResults && !vm.running) {
            Button(onClick = onShare) { Text("Share results") }
            vm.savedTo?.let { Text("Also saved to $it", style = MaterialTheme.typography.bodySmall) }
        }
    }
}

private fun share(context: Context, text: String) {
    val send = Intent(Intent.ACTION_SEND)
        .setType("text/plain")
        .putExtra(Intent.EXTRA_SUBJECT, "NightStack test results")
        .putExtra(Intent.EXTRA_TEXT, text)
    context.startActivity(Intent.createChooser(send, "Share results"))
}
