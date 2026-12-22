package io.github.jingbiaomei.nightstack

import android.Manifest
import android.app.Application
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.provider.DocumentsContract
import android.provider.OpenableColumns
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Slider
import androidx.compose.material3.SliderState
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableDoubleStateOf
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import androidx.lifecycle.viewmodel.compose.viewModel
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlin.math.roundToInt

/** A kind of stack the app makes. */
data class StackKind(val mode: String, val title: String, val description: String)

val stackKinds = listOf(
    StackKind(
        "lighten",
        "Trails",
        "Keeps the brightest value of each pixel, so whatever moves and shines draws a trail: stars, car lights, " +
            "planes. Fireworks and lightning add up.",
    ),
    StackKind("comet", "Comet trails", "Trails that fade behind whatever made them, like comets."),
    StackKind(
        "mean",
        "Average",
        "The average of all the photos: less noise, silky water and smooth clouds, and people passing by fade away.",
    ),
)

private val stepTitles = listOf("Photos", "Stack", "Save")

/**
 * The new stack being set up: the photos chosen and the settings, kept across screen rotations.
 * The settings are remembered for next time.
 */
class NewStackViewModel(app: Application) : AndroidViewModel(app) {
    private val resolver = app.contentResolver
    private val prefs = app.getSharedPreferences("new_stack", Context.MODE_PRIVATE)
    val thumbnails = Thumbnails(app)

    var step by mutableIntStateOf(0)

    var inputs by mutableStateOf<List<StackInput>>(emptyList())
        private set
    private var sizes: Map<Uri, Long> = emptyMap()
    /** Photos tapped to be left out. */
    var leftOut by mutableStateOf<Set<Uri>>(emptySet())
        private set
    /** Files in the chosen folder that are not JPEGs (skipped for now). */
    var otherFiles by mutableIntStateOf(0)
        private set
    var listing by mutableStateOf(false)
        private set
    private var grants: List<Uri> = emptyList()

    var mode by mutableStateOf(prefs.getString("mode", null)?.takeIf { m -> stackKinds.any { it.mode == m } } ?: "lighten")
    var cometLength by mutableFloatStateOf(prefs.getFloat("comet_length", 30f))
    var format by mutableStateOf(prefs.getString("format", "jpeg") ?: "jpeg")
    var video by mutableStateOf(prefs.getBoolean("video", false))
    var videoShortSide by mutableIntStateOf(prefs.getInt("video_short_side", 2160))
    var videoFps by mutableIntStateOf(prefs.getInt("video_fps", 30))

    val kept: List<StackInput> get() = inputs.filter { it.uri !in leftOut }
    val keptMb: Double get() = kept.sumOf { sizes[it.uri] ?: 0L } / 1e6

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
            val bytes = mutableMapOf<Uri, Long>()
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
                            val uri = DocumentsContract.buildDocumentUriUsingTree(tree, c.getString(0))
                            found += StackInput(uri, name)
                            bytes[uri] = c.getLong(3)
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
            val bytes = mutableMapOf<Uri, Long>()
            val found = uris.map { uri ->
                var name = uri.lastPathSegment ?: "photo.jpg"
                quietly {
                    resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE), null, null, null)?.use { c ->
                        if (c.moveToFirst()) {
                            name = c.getString(0) ?: name
                            bytes[uri] = c.getLong(1)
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

    private fun setInputs(found: List<StackInput>, bytes: Map<Uri, Long>, newGrants: List<Uri>) {
        release(grants - newGrants.toSet())
        grants = newGrants
        inputs = found.sortedWith(compareBy(String.CASE_INSENSITIVE_ORDER) { it.name })
        sizes = bytes
        leftOut = emptySet()
        thumbnails.clear()
    }

    private fun release(uris: Collection<Uri>) = uris.forEach {
        quietly { resolver.releasePersistableUriPermission(it, Intent.FLAG_GRANT_READ_URI_PERMISSION) }
    }

    fun toggle(input: StackInput) {
        leftOut = if (input.uri in leftOut) leftOut - input.uri else leftOut + input.uri
    }

    fun keepAll() {
        leftOut = emptySet()
    }

    /** Back to choosing photos. */
    fun chooseAgain() {
        setInputs(emptyList(), emptyMap(), emptyList())
        otherFiles = 0
    }

    /** Starts stacking; the job takes over the permissions to read the photos. */
    fun start() {
        prefs.edit()
            .putString("mode", mode)
            .putFloat("comet_length", cometLength)
            .putString("format", format)
            .putBoolean("video", video)
            .putInt("video_short_side", videoShortSide)
            .putInt("video_fps", videoFps)
            .apply()
        val videoSpec = if (video) VideoSpec(videoShortSide, videoFps) else null
        StackJob.start(getApplication(), StackSpec(mode, cometLength, format, kept, grants, videoSpec))
        grants = emptyList()
        clear()
    }

    /** Gives up on this stack. */
    fun close() {
        release(grants)
        grants = emptyList()
        clear()
    }

    private fun clear() {
        inputs = emptyList()
        sizes = emptyMap()
        leftOut = emptySet()
        otherFiles = 0
        step = 0
        thumbnails.clear()
    }

    override fun onCleared() = release(grants)
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun NewStackScreen(nav: Navigator, vm: NewStackViewModel = viewModel()) {
    val context = LocalContext.current
    val folderPicker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) { vm.chooseFolder(it) }
    val filePicker = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { vm.chooseFiles(it) }
    val begin = {
        vm.start()
        nav.replace(Screen.Job)
    }
    // Ask once to show the progress notification; stacking runs whatever the answer.
    val notifications = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { begin() }
    val startStacking = {
        val needsAsking = Build.VERSION.SDK_INT >= 33 &&
            context.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
        if (needsAsking) notifications.launch(Manifest.permission.POST_NOTIFICATIONS) else begin()
    }
    val close = {
        vm.close()
        nav.back()
    }
    BackHandler(enabled = vm.step > 0) { vm.step-- }
    BackHandler(enabled = vm.step == 0) { close() }
    val canGoOn = vm.kept.size >= 2 && !vm.listing

    Scaffold(
        topBar = {
            Column {
                BackBar("New stack", onBack = close, icon = NightIcons.Close, iconDescription = "Close")
                Steps(vm.step, enabled = canGoOn) { vm.step = it }
            }
        },
        bottomBar = {
            Surface(color = MaterialTheme.colorScheme.surfaceContainer) {
                Row(
                    Modifier.fillMaxWidth().navigationBarsPadding().padding(horizontal = 16.dp, vertical = 12.dp),
                    horizontalArrangement = Arrangement.spacedBy(12.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    if (vm.step > 0) {
                        OutlinedButton(onClick = { vm.step-- }, modifier = Modifier.height(56.dp)) { Text("Back") }
                    }
                    val last = vm.step == stepTitles.lastIndex
                    Button(
                        enabled = canGoOn,
                        onClick = { if (last) startStacking() else vm.step++ },
                        modifier = Modifier.weight(1f).height(56.dp),
                    ) {
                        Text(
                            when {
                                last -> "Stack ${photos(vm.kept.size)}"
                                vm.inputs.isEmpty() || canGoOn -> "Next"
                                else -> "Keep at least 2 photos"
                            },
                            style = MaterialTheme.typography.titleMedium,
                        )
                    }
                }
            }
        },
    ) { padding ->
        AnimatedContent(
            targetState = vm.step,
            transitionSpec = { fadeIn() togetherWith fadeOut() },
            modifier = Modifier.fillMaxSize().padding(padding),
            label = "step",
        ) { step ->
            when (step) {
                0 -> PhotosStep(vm, onFolder = { folderPicker.launch(null) }, onFiles = { filePicker.launch(arrayOf("image/jpeg")) })
                1 -> KindStep(vm)
                else -> SaveStep(vm)
            }
        }
    }
}

/** The three steps, the current one lit; tapping a step goes to it once photos are chosen. */
@Composable
private fun Steps(current: Int, enabled: Boolean, onStep: (Int) -> Unit) {
    Row(
        Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 4.dp),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        stepTitles.forEachIndexed { i, title ->
            val lit = i <= current
            val colour = if (lit) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.outline
            Row(
                Modifier
                    .weight(1f)
                    .clip(RoundedCornerShape(8.dp))
                    .clickable(enabled = enabled || i < current) { onStep(i) }
                    .padding(vertical = 6.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.Center,
            ) {
                Box(
                    Modifier.size(24.dp).clip(CircleShape).background(if (lit) colour else MaterialTheme.colorScheme.surfaceContainerHigh),
                    contentAlignment = Alignment.Center,
                ) {
                    if (i < current) {
                        Icon(NightIcons.Check, null, Modifier.size(16.dp), tint = MaterialTheme.colorScheme.onPrimary)
                    } else {
                        Text(
                            "${i + 1}",
                            style = MaterialTheme.typography.labelMedium,
                            color = if (lit) MaterialTheme.colorScheme.onPrimary else MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                }
                Spacer(Modifier.width(8.dp))
                Text(
                    title,
                    style = MaterialTheme.typography.labelLarge,
                    color = if (i == current) MaterialTheme.colorScheme.onSurface else MaterialTheme.colorScheme.onSurfaceVariant,
                    fontWeight = if (i == current) FontWeight.SemiBold else FontWeight.Normal,
                )
            }
        }
    }
}

@Composable
private fun PhotosStep(vm: NewStackViewModel, onFolder: () -> Unit, onFiles: () -> Unit) {
    when {
        vm.listing -> Column(
            Modifier.fillMaxSize(),
            verticalArrangement = Arrangement.Center,
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            CircularProgressIndicator()
            Spacer(Modifier.height(16.dp))
            Text("Reading the folder...")
        }
        vm.inputs.isEmpty() -> ChooseSource(vm.otherFiles, onFolder, onFiles)
        else -> PhotoGrid(vm)
    }
}

@Composable
private fun ChooseSource(otherFiles: Int, onFolder: () -> Unit, onFiles: () -> Unit) {
    LazyColumn(contentPadding = PaddingValues(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        item {
            Text("Choose the photos", style = MaterialTheme.typography.headlineSmall)
            Spacer(Modifier.height(4.dp))
            Text(
                "A sequence of JPEGs shot from a tripod, one after another. They are stacked in name order, " +
                    "and only read: the photos themselves are never changed.",
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        item {
            BigChoice(NightIcons.Folder, "A folder", "Every JPEG in it, for example a camera card's DCIM folder through a card reader.", onFolder)
        }
        item { BigChoice(NightIcons.Photos, "Some photos", "Pick the photos one by one, or a range of them.", onFiles) }
        if (otherFiles > 0) {
            item { Text("That folder has no JPEGs: only JPEGs can be stacked for now.", color = MaterialTheme.colorScheme.tertiary) }
        }
    }
}

@Composable
private fun BigChoice(icon: androidx.compose.ui.graphics.vector.ImageVector, title: String, text: String, onClick: () -> Unit) {
    Card(onClick = onClick, modifier = Modifier.fillMaxWidth()) {
        Row(Modifier.padding(20.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(16.dp)) {
            Box(
                Modifier.size(48.dp).clip(CircleShape).background(MaterialTheme.colorScheme.primaryContainer),
                contentAlignment = Alignment.Center,
            ) { Icon(icon, null, tint = MaterialTheme.colorScheme.onPrimaryContainer) }
            Column(Modifier.weight(1f)) {
                Text(title, style = MaterialTheme.typography.titleMedium)
                Text(text, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            Icon(NightIcons.ChevronRight, null)
        }
    }
}

@Composable
private fun PhotoGrid(vm: NewStackViewModel) {
    LazyVerticalGrid(
        columns = GridCells.Adaptive(84.dp),
        contentPadding = PaddingValues(16.dp),
        horizontalArrangement = Arrangement.spacedBy(6.dp),
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        item(span = { GridItemSpan(maxLineSpan) }) {
            Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Column(Modifier.weight(1f)) {
                        Text(
                            "${photos(vm.kept.size)} · " + if (vm.keptMb >= 1000) "%.1f GB".format(vm.keptMb / 1000) else "%.0f MB".format(vm.keptMb),
                            style = MaterialTheme.typography.titleLarge,
                        )
                        Text(
                            "${vm.inputs.first().name} to ${vm.inputs.last().name}",
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                    TextButton(onClick = vm::chooseAgain) { Text("Choose again") }
                }
                if (vm.otherFiles > 0) {
                    Text(
                        "${vm.otherFiles} other files in the folder are left out: only JPEGs can be stacked for now.",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
                // The same height either way, so the photos do not jump when the first is left out.
                Row(Modifier.heightIn(min = 48.dp), verticalAlignment = Alignment.CenterVertically) {
                    if (vm.leftOut.isEmpty()) {
                        Text(
                            "Tap a photo to leave it out, for example one spoiled by a torch or a knock to the tripod.",
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    } else {
                        Text(
                            "${vm.leftOut.size} left out",
                            style = MaterialTheme.typography.bodyMedium,
                            color = MaterialTheme.colorScheme.tertiary,
                            modifier = Modifier.weight(1f),
                        )
                        TextButton(onClick = vm::keepAll) { Text("Keep all") }
                    }
                }
            }
        }
        items(vm.inputs, key = { it.uri.toString() }) { input ->
            PhotoCell(vm, input, left = input.uri in vm.leftOut) { vm.toggle(input) }
        }
    }
}

@Composable
private fun PhotoCell(vm: NewStackViewModel, input: StackInput, left: Boolean, onClick: () -> Unit) {
    val thumb by produceState(vm.thumbnails.cached(input.uri), input.uri) {
        if (value == null) value = vm.thumbnails.load(input.uri)
    }
    Box(
        Modifier
            .aspectRatio(3f / 2f)
            .clip(RoundedCornerShape(6.dp))
            .background(MaterialTheme.colorScheme.surfaceContainerHigh)
            .clickable(onClickLabel = if (left) "Keep this photo" else "Leave this photo out", onClick = onClick),
    ) {
        thumb?.let {
            Image(
                it.asImageBitmap(),
                input.name,
                Modifier.fillMaxSize().alpha(if (left) 0.25f else 1f),
                contentScale = ContentScale.Crop,
            )
        }
        if (left) {
            Box(
                Modifier.align(Alignment.Center).size(28.dp).clip(CircleShape).background(MaterialTheme.colorScheme.tertiary),
                contentAlignment = Alignment.Center,
            ) { Icon(NightIcons.Close, "Left out", Modifier.size(18.dp), tint = MaterialTheme.colorScheme.onTertiary) }
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun KindStep(vm: NewStackViewModel) {
    LazyColumn(contentPadding = PaddingValues(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        item { Text("What to make", style = MaterialTheme.typography.headlineSmall) }
        stackKinds.forEach { kind ->
            item(key = kind.mode) {
                val selected = vm.mode == kind.mode
                ChoiceCard(selected, onClick = { vm.mode = kind.mode }) {
                    Row(horizontalArrangement = Arrangement.spacedBy(16.dp), verticalAlignment = Alignment.CenterVertically) {
                        KindIllustration(kind.mode, Modifier.size(width = 120.dp, height = 80.dp).clip(RoundedCornerShape(10.dp)))
                        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                            Text(kind.title, style = MaterialTheme.typography.titleMedium)
                            Text(kind.description, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        }
                    }
                    if (selected && kind.mode == "comet") {
                        Spacer(Modifier.height(12.dp))
                        Text("Trails fade over ${photos(vm.cometLength.roundToInt())}", style = MaterialTheme.typography.bodyMedium)
                        val slider = remember { SliderState(vm.cometLength, 0, 5f..200f) }
                        Slider(slider, onValueChange = {
                            slider.value = it
                            vm.cometLength = it
                        })
                        Text(
                            "Longer trails suit longer sequences: ${vm.kept.size} photos are chosen.",
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun SaveStep(vm: NewStackViewModel) {
    LazyColumn(contentPadding = PaddingValues(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        item { Text("Save as", style = MaterialTheme.typography.headlineSmall) }
        item {
            ChoiceCard(vm.format == "jpeg", onClick = { vm.format = "jpeg" }) {
                Text("JPEG", style = MaterialTheme.typography.titleMedium)
                Text(
                    "To view and share. Keeps the first photo's camera, lens, time and place.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
        item {
            ChoiceCard(vm.format == "tiff", onClick = { vm.format = "tiff" }) {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text("16-bit TIFF", style = MaterialTheme.typography.titleMedium)
                    if (vm.mode == "mean") {
                        Text(
                            "Best for an average",
                            style = MaterialTheme.typography.labelMedium,
                            color = MaterialTheme.colorScheme.onTertiaryContainer,
                            modifier = Modifier.clip(RoundedCornerShape(6.dp)).background(MaterialTheme.colorScheme.tertiaryContainer)
                                .padding(horizontal = 6.dp, vertical = 2.dp),
                        )
                    }
                }
                Text(
                    "To edit further, for example in Lightroom. Large files; most galleries cannot show them.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
        item { Text("Video", style = MaterialTheme.typography.headlineSmall, modifier = Modifier.padding(top = 8.dp)) }
        item {
            Card(Modifier.fillMaxWidth()) {
                Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    Row(
                        Modifier.fillMaxWidth().clickable { vm.video = !vm.video },
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Text("Make a video of the stack growing", Modifier.weight(1f), style = MaterialTheme.typography.titleMedium)
                        Switch(checked = vm.video, onCheckedChange = { vm.video = it })
                    }
                    if (vm.video) {
                        Choices(listOf(2160 to "4K", 1080 to "HD (1080p)"), vm.videoShortSide) { vm.videoShortSide = it }
                        Choices(listOf(24, 30, 60).map { it to "$it fps" }, vm.videoFps) { vm.videoFps = it }
                        val n = vm.kept.size
                        Text(
                            "One photo per frame: ${photos(n)} make %.1f s, then the finished picture for ${StackJob.VIDEO_HOLD_SECONDS} s. "
                                .format(n.toDouble() / vm.videoFps) +
                                "A video is made in one go: if Android stops the app, it starts again.",
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                }
            }
        }
        item {
            val kind = stackKinds.first { it.mode == vm.mode }.title
            val where = if (vm.format == "tiff") "a 16-bit TIFF" else "a JPEG"
            val video = if (vm.video) ", and a ${if (vm.videoShortSide == 2160) "4K" else "HD"} video at ${vm.videoFps} fps in Movies/NightStack" else ""
            Text(
                "$kind from ${photos(vm.kept.size)}, saved as $where in Pictures/NightStack$video. " +
                    "Stacking carries on with the screen off or in another app.",
                style = MaterialTheme.typography.bodyMedium,
                modifier = Modifier.padding(top = 8.dp),
            )
        }
    }
}

/** A card that is one of several choices: lit and ticked when chosen. */
@Composable
private fun ChoiceCard(selected: Boolean, onClick: () -> Unit, content: @Composable () -> Unit) {
    Card(
        onClick = onClick,
        modifier = Modifier.fillMaxWidth(),
        border = if (selected) BorderStroke(2.dp, MaterialTheme.colorScheme.primary) else null,
        colors = CardDefaults.cardColors(
            containerColor = if (selected) MaterialTheme.colorScheme.surfaceContainerHighest else MaterialTheme.colorScheme.surfaceContainerHigh,
        ),
    ) {
        Box {
            Column(Modifier.padding(16.dp).padding(end = if (selected) 24.dp else 0.dp)) { content() }
            if (selected) {
                Box(
                    Modifier.align(Alignment.TopEnd).padding(10.dp).size(22.dp).clip(CircleShape).background(MaterialTheme.colorScheme.primary),
                    contentAlignment = Alignment.Center,
                ) { Icon(NightIcons.Check, "Chosen", Modifier.size(16.dp), tint = MaterialTheme.colorScheme.onPrimary) }
            }
        }
    }
}

@Composable
internal fun <T> Choices(options: List<Pair<T, String>>, selected: T, onSelect: (T) -> Unit) {
    SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
        options.forEachIndexed { i, (value, label) ->
            SegmentedButton(
                selected = selected == value,
                onClick = { onSelect(value) },
                shape = SegmentedButtonDefaults.itemShape(i, options.size),
            ) { Text(label) }
        }
    }
}
