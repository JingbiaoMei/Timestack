package io.github.jingbiaomei.nightstack

import android.Manifest
import android.app.Application
import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.provider.DocumentsContract
import android.provider.OpenableColumns
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Slider
import androidx.compose.material3.SliderState
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableDoubleStateOf
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import androidx.lifecycle.viewmodel.compose.viewModel
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlin.math.roundToInt

/** The photos chosen and the settings, kept across screen rotations. */
class StackViewModel(app: Application) : AndroidViewModel(app) {
    private val resolver = app.contentResolver

    var inputs by mutableStateOf<List<StackInput>>(emptyList())
        private set
    var sizeMb by mutableDoubleStateOf(0.0)
        private set
    /** Files in the chosen folder that are not JPEGs (skipped for now). */
    var otherFiles by mutableIntStateOf(0)
        private set
    var listing by mutableStateOf(false)
        private set
    private var grants: List<Uri> = emptyList()

    var mode by mutableStateOf("lighten")
    var cometLength by mutableFloatStateOf(30f)
    var format by mutableStateOf("jpeg")
    var video by mutableStateOf(false)
    var videoShortSide by mutableIntStateOf(2160)
    var videoFps by mutableIntStateOf(30)

    var unfinished by mutableStateOf<Pair<StackSpec, Int>?>(null)
        private set

    init {
        refreshUnfinished()
    }

    fun refreshUnfinished() {
        viewModelScope.launch(Dispatchers.IO) {
            val u = StackJob.unfinished(getApplication())
            withContext(Dispatchers.Main) { unfinished = u }
        }
    }

    private fun keep(uri: Uri) {
        quietly { resolver.takePersistableUriPermission(uri, Intent.FLAG_GRANT_READ_URI_PERMISSION) }
    }

    /** Every JPEG in the folder, in name order. */
    fun chooseFolder(tree: Uri?) {
        tree ?: return
        keep(tree)
        listing = true
        viewModelScope.launch(Dispatchers.IO) {
            val found = mutableListOf<StackInput>()
            var bytes = 0L
            var others = 0
            quietly {
                val children = DocumentsContract.buildChildDocumentsUriUsingTree(tree, DocumentsContract.getTreeDocumentId(tree))
                val columns = arrayOf(
                    DocumentsContract.Document.COLUMN_DOCUMENT_ID,
                    DocumentsContract.Document.COLUMN_DISPLAY_NAME,
                    DocumentsContract.Document.COLUMN_MIME_TYPE,
                    DocumentsContract.Document.COLUMN_SIZE,
                )
                resolver.query(children, columns, null, null, null)?.use { c ->
                    while (c.moveToNext()) {
                        val name = c.getString(1) ?: continue
                        val mime = c.getString(2) ?: ""
                        if (mime == DocumentsContract.Document.MIME_TYPE_DIR) continue
                        if (mime == "image/jpeg" || name.lowercase().let { it.endsWith(".jpg") || it.endsWith(".jpeg") }) {
                            found += StackInput(DocumentsContract.buildDocumentUriUsingTree(tree, c.getString(0)), name)
                            bytes += c.getLong(3)
                        } else if (!name.startsWith(".")) {
                            others++
                        }
                    }
                }
            }
            withContext(Dispatchers.Main) {
                setInputs(found, bytes, listOf(tree))
                otherFiles = others
                listing = false
            }
        }
    }

    /** The chosen JPEGs, in name order. */
    fun chooseFiles(uris: List<Uri>) {
        if (uris.isEmpty()) return
        uris.forEach(::keep)
        listing = true
        viewModelScope.launch(Dispatchers.IO) {
            var bytes = 0L
            val found = uris.map { uri ->
                var name = uri.lastPathSegment ?: "photo.jpg"
                quietly {
                    resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE), null, null, null)?.use { c ->
                        if (c.moveToFirst()) {
                            name = c.getString(0) ?: name
                            bytes += c.getLong(1)
                        }
                    }
                }
                StackInput(uri, name)
            }
            withContext(Dispatchers.Main) {
                setInputs(found, bytes, uris)
                otherFiles = 0
                listing = false
            }
        }
    }

    private fun setInputs(found: List<StackInput>, bytes: Long, newGrants: List<Uri>) {
        // Give back the permissions for the previous choice.
        (grants - newGrants.toSet()).forEach {
            quietly { resolver.releasePersistableUriPermission(it, Intent.FLAG_GRANT_READ_URI_PERMISSION) }
        }
        grants = newGrants
        inputs = found.sortedWith(compareBy(String.CASE_INSENSITIVE_ORDER) { it.name })
        sizeMb = bytes / 1e6
    }

    fun start() {
        val videoSpec = if (video) VideoSpec(videoShortSide, videoFps) else null
        StackJob.start(getApplication(), StackSpec(mode, cometLength, format, inputs, grants, videoSpec))
        unfinished = null
    }

    fun resume() {
        StackJob.resume(getApplication())
        unfinished = null
    }

    fun discard() {
        StackJob.discard(getApplication())
        unfinished = null
    }
}

private val modes = listOf(
    Triple("lighten", "Star trails", "Keeps the brightest value of each pixel, so stars draw trails."),
    Triple("comet", "Comet trails", "Star trails that fade behind each star, like comets."),
    Triple("mean", "Mean", "The average of all photos: less noise, and smooth water and clouds. Best saved as a 16-bit TIFF."),
)

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun StackScreen(modifier: Modifier = Modifier, vm: StackViewModel = viewModel()) {
    val context = LocalContext.current
    val state by StackJob.state.collectAsState()
    // A job stopped by Android leaves a checkpoint: offer to carry on.
    LaunchedEffect(state) { if (state is StackState.Idle) vm.refreshUnfinished() }
    val folderPicker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) { vm.chooseFolder(it) }
    val filePicker = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { vm.chooseFiles(it) }
    // Ask once to show the progress notification; stacking runs whatever the answer.
    val notifications = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { vm.start() }
    val startStacking = {
        val needsAsking = Build.VERSION.SDK_INT >= 33 &&
            context.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
        if (needsAsking) notifications.launch(Manifest.permission.POST_NOTIFICATIONS) else vm.start()
    }

    LazyColumn(
        modifier = modifier.fillMaxSize(),
        contentPadding = PaddingValues(16.dp),
        verticalArrangement = Arrangement.spacedBy(16.dp),
    ) {
        item {
            Text("Stack night photos", style = MaterialTheme.typography.headlineSmall)
            Text(
                "Choose a sequence of JPEGs shot from a tripod. Everything stays on this phone.",
                style = MaterialTheme.typography.bodyMedium,
            )
        }

        val unfinished = vm.unfinished
        if (unfinished != null && state !is StackState.Running) {
            item {
                Section("Unfinished stack") {
                    val (spec, done) = unfinished
                    if (spec.video != null || done == 0) {
                        Text(
                            "${StackJob.modeTitle(spec.mode)} of ${spec.inputs.size} photos" +
                                (if (spec.video != null) " with a video" else "") +
                                ": the app was stopped before it finished. " +
                                (if (spec.video != null) "A video is made in one go, so it starts again." else ""),
                        )
                    } else {
                        Text("${StackJob.modeTitle(spec.mode)}: $done of ${spec.inputs.size} photos done when the app was stopped.")
                    }
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        Button(onClick = vm::resume) { Text(if (spec.video != null || done == 0) "Start again" else "Carry on") }
                        TextButton(onClick = vm::discard) { Text("Discard") }
                    }
                }
            }
        }

        when (val s = state) {
            is StackState.Running -> item { Progress(s) }
            is StackState.Finished -> item { Result(s, context) }
            is StackState.Failed -> item {
                Section("Stacking failed") {
                    Text(s.message)
                    TextButton(onClick = StackJob::reset) { Text("OK") }
                }
            }
            StackState.Idle -> Unit
        }

        if (state is StackState.Running) return@LazyColumn

        item {
            Section("Photos") {
                when {
                    vm.listing -> Text("Reading the folder...")
                    vm.inputs.isEmpty() -> Text("None chosen yet.")
                    else -> {
                        Text("${vm.inputs.size} JPEGs · %.1f GB".format(vm.sizeMb / 1000))
                        Text("${vm.inputs.first().name} to ${vm.inputs.last().name}", style = MaterialTheme.typography.bodySmall)
                    }
                }
                if (vm.otherFiles > 0) {
                    Text(
                        "${vm.otherFiles} other files in the folder are left out: only JPEGs can be stacked for now.",
                        style = MaterialTheme.typography.bodySmall,
                    )
                }
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Button(onClick = { folderPicker.launch(null) }) { Text("Choose a folder") }
                    OutlinedButton(onClick = { filePicker.launch(arrayOf("image/jpeg")) }) { Text("Choose photos") }
                }
            }
        }

        item {
            Section("Stack") {
                SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
                    modes.forEachIndexed { i, (key, label, _) ->
                        SegmentedButton(
                            selected = vm.mode == key,
                            onClick = { vm.mode = key },
                            shape = SegmentedButtonDefaults.itemShape(i, modes.size),
                        ) { Text(label, maxLines = 1) }
                    }
                }
                Text(modes.first { it.first == vm.mode }.third, style = MaterialTheme.typography.bodySmall)
                if (vm.mode == "comet") {
                    Text("Trails fade over ${vm.cometLength.roundToInt()} photos")
                    val slider = remember { SliderState(vm.cometLength, 0, 5f..200f) }
                    Slider(slider, onValueChange = {
                        slider.value = it
                        vm.cometLength = it
                    })
                }
            }
        }

        item {
            Section("Save as") {
                val formats = listOf("jpeg" to "JPEG", "tiff" to "16-bit TIFF")
                SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
                    formats.forEachIndexed { i, (key, label) ->
                        SegmentedButton(
                            selected = vm.format == key,
                            onClick = { vm.format = key },
                            shape = SegmentedButtonDefaults.itemShape(i, formats.size),
                        ) { Text(label) }
                    }
                }
                Text(
                    if (vm.format == "jpeg") "To view and share. Saved in Pictures/NightStack."
                    else "To edit further, for example in Lightroom. Large files; most galleries cannot show them.",
                    style = MaterialTheme.typography.bodySmall,
                )
            }
        }

        item {
            Section("Video") {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    Switch(checked = vm.video, onCheckedChange = { vm.video = it })
                    Text("Also make a video of the stack growing")
                }
                if (vm.video) {
                    val sizes = listOf(2160 to "4K", 1080 to "HD (1080p)")
                    SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
                        sizes.forEachIndexed { i, (side, label) ->
                            SegmentedButton(
                                selected = vm.videoShortSide == side,
                                onClick = { vm.videoShortSide = side },
                                shape = SegmentedButtonDefaults.itemShape(i, sizes.size),
                            ) { Text(label) }
                        }
                    }
                    val rates = listOf(24, 30, 60)
                    SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
                        rates.forEachIndexed { i, fps ->
                            SegmentedButton(
                                selected = vm.videoFps == fps,
                                onClick = { vm.videoFps = fps },
                                shape = SegmentedButtonDefaults.itemShape(i, rates.size),
                            ) { Text("$fps fps") }
                        }
                    }
                    val photos = vm.inputs.size
                    val length = if (photos > 0) " %d photos make %.1f s,".format(photos, photos.toDouble() / vm.videoFps) else ""
                    Text(
                        "One photo per frame:$length then the finished picture for ${StackJob.VIDEO_HOLD_SECONDS} s. " +
                            "Saved in Movies/NightStack. A video is made in one go: if Android stops the app, it starts again.",
                        style = MaterialTheme.typography.bodySmall,
                    )
                }
            }
        }

        item {
            Button(
                enabled = vm.inputs.size >= 2 && !vm.listing,
                onClick = startStacking,
                modifier = Modifier.fillMaxWidth(),
            ) { Text(if (vm.inputs.size >= 2) "Stack ${vm.inputs.size} photos" else "Choose at least 2 photos") }
        }
    }
}

@Composable
private fun Progress(s: StackState.Running) {
    Section(if (s.saving) "Saving" else "Stacking") {
        s.preview?.let {
            Image(it.asImageBitmap(), "The stack so far", Modifier.fillMaxWidth(), contentScale = ContentScale.FillWidth)
        }
        if (s.saving) {
            LinearProgressIndicator(Modifier.fillMaxWidth())
            Text("Saving the result...")
        } else {
            LinearProgressIndicator(progress = { if (s.total > 0) s.done.toFloat() / s.total else 0f }, modifier = Modifier.fillMaxWidth())
            val left = if (s.framesPerSecond > 0) " · about ${((s.total - s.done) / s.framesPerSecond).roundToInt()} s left" else ""
            Text("${s.done} of ${s.total} photos" + (if (s.framesPerSecond > 0) " · %.1f a second".format(s.framesPerSecond) else "") + left)
        }
        if (s.skipped > 0) Text("${s.skipped} skipped", style = MaterialTheme.typography.bodySmall)
        Text(
            "Stacking carries on with the screen off or in another app.",
            style = MaterialTheme.typography.bodySmall,
        )
        if (!s.saving) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                TextButton(onClick = StackJob::cancel) { Text("Cancel") }
            }
        }
    }
}

@Composable
private fun Result(s: StackState.Finished, context: Context) {
    Section("Done") {
        s.preview?.let {
            Image(it.asImageBitmap(), "The result", Modifier.fillMaxWidth(), contentScale = ContentScale.FillWidth)
        }
        Text("${s.frames} photos stacked in %.0f s.".format(s.seconds))
        Text("Saved to ${s.picture.location}", style = MaterialTheme.typography.bodySmall)
        s.video?.let { Text("Video saved to ${it.location}", style = MaterialTheme.typography.bodySmall) }
        s.videoNote?.let { Text(it, style = MaterialTheme.typography.bodySmall) }
        if (s.skipped.isNotEmpty()) {
            Text("${s.skipped.size} skipped:", style = MaterialTheme.typography.bodySmall)
            s.skipped.take(5).forEach { Text("${it.name}: ${it.reason}", style = MaterialTheme.typography.bodySmall) }
            if (s.skipped.size > 5) Text("and ${s.skipped.size - 5} more", style = MaterialTheme.typography.bodySmall)
        }
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Button(onClick = { open(context, s.picture) }) { Text("Open") }
            OutlinedButton(onClick = { share(context, s.picture) }) { Text("Share") }
        }
        s.video?.let { video ->
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Button(onClick = { open(context, video) }) { Text("Play video") }
                OutlinedButton(onClick = { share(context, video) }) { Text("Share video") }
            }
        }
        TextButton(onClick = StackJob::reset) { Text("New stack") }
    }
}

private fun open(context: Context, file: Saved) {
    val view = Intent(Intent.ACTION_VIEW).setDataAndType(file.uri, file.mime).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
    try {
        context.startActivity(view)
    } catch (_: ActivityNotFoundException) {
        android.widget.Toast.makeText(context, "No app on this phone can open this file.", android.widget.Toast.LENGTH_LONG).show()
    }
}

private fun share(context: Context, file: Saved) {
    val send = Intent(Intent.ACTION_SEND).setType(file.mime).putExtra(Intent.EXTRA_STREAM, file.uri).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
    context.startActivity(Intent.createChooser(send, "Share"))
}
