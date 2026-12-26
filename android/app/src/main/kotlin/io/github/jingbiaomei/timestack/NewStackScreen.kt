package io.github.jingbiaomei.timestack

import android.Manifest
import android.app.Application
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.provider.DocumentsContract
import android.provider.OpenableColumns
import androidx.annotation.StringRes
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
import androidx.compose.foundation.selection.toggleable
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
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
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
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.ViewModelProvider
import androidx.lifecycle.viewModelScope
import androidx.lifecycle.viewmodel.compose.viewModel
import kotlin.math.roundToInt
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/**
 * A kind of stack the app makes, or a style of time lapse: its name and what it does, as string
 * resources. The description may take one number, the most photos the kind takes.
 */
data class StackKind(val mode: String, @StringRes val title: Int, @StringRes val description: Int)

val stackKinds = listOf(
    StackKind("lighten", R.string.kind_trails, R.string.kind_trails_text),
    StackKind("comet", R.string.kind_comet, R.string.kind_comet_text),
    StackKind("mean", R.string.kind_average, R.string.kind_average_text),
    StackKind("median", R.string.kind_median, R.string.kind_median_text),
    StackKind(NIGHT, R.string.kind_nightscape, R.string.kind_nightscape_text),
    StackKind("hdr", R.string.kind_hdr, R.string.kind_hdr_text),
    StackKind("darken", R.string.kind_darkest, R.string.kind_darkest_text),
)

/** Time lapse styles: each photo becomes a video frame, showing the stack after that photo. */
val timeLapseStyles = listOf(
    StackKind("latest", R.string.style_plain, R.string.style_plain_text),
    StackKind("comet", R.string.kind_comet, R.string.style_comet_text),
    StackKind("lighten", R.string.style_trails, R.string.style_trails_text),
    StackKind("mean", R.string.style_average, R.string.style_average_text),
    StackKind("darken", R.string.style_darkest, R.string.style_darkest_text),
)

/**
 * A video of a stack in [mode] building up, beside the stack itself; null if it cannot be shown
 * building up (without passers-by is only known once every photo is in).
 */
private fun buildingUp(mode: String): StackKind? = timeLapseStyles.firstOrNull { it.mode == mode && mode != "latest" }

@Composable
private fun kindDescription(kind: StackKind) = stringResource(kind.description, StackJob.MAX_MEDIAN_PHOTOS)

/**
 * Something new to [make] being set up: the photos chosen and the settings, kept across screen
 * rotations. The settings are remembered for next time.
 */
class NewStackViewModel(app: Application, val make: Make) : AndroidViewModel(app) {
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

    val timeLapse get() = make == Make.TimeLapse
    val kinds = when (make) {
        Make.Stack -> stackKinds
        Make.TimeLapse -> timeLapseStyles
        // A few exposures of one view make no time lapse.
        Make.Both -> stackKinds.filter { it.mode != "hdr" && it.mode != NIGHT }
    }
    val stepTitles = if (timeLapse) {
        listOf(R.string.step_photos, R.string.step_style, R.string.step_video)
    } else {
        listOf(R.string.step_photos, R.string.step_stack, R.string.step_save)
    }
    private val modeKey = if (timeLapse) "time_lapse_mode" else "mode"

    var mode by mutableStateOf(prefs.getString(modeKey, null)?.takeIf { m -> kinds.any { it.mode == m } } ?: kinds.first().mode)
    var cometLength by mutableFloatStateOf(prefs.getFloat("comet_length", 30f))
    /** Line up photos taken by hand, for the kinds that can. */
    var lineUp by mutableStateOf(prefs.getBoolean("line_up", true))
    val canLineUp get() = !timeLapse && StackSpec.canLineUp(mode)
    var format by mutableStateOf(prefs.getString("format", "jpeg") ?: "jpeg")
    var videoShortSide by mutableIntStateOf(prefs.getInt("video_short_side", 2160))
    var videoFps by mutableIntStateOf(prefs.getInt("video_fps", 30))
    /** Beside a stack, a video of the photos as they are rather than of the stack building up. */
    var plainVideo by mutableStateOf(prefs.getBoolean("plain_video", true))
    /** The video beside a stack is plain: chosen so, or the stack cannot be shown building up. */
    val videoIsPlain get() = plainVideo || buildingUp(mode) == null
    val holdSeconds get() = StackJob.holdSeconds(mode, plain = make == Make.Both && videoIsPlain)
    /** More photos are chosen than the kind of stack can take. */
    val tooMany get() = (mode == "median" || mode == NIGHT) && kept.size > StackJob.MAX_MEDIAN_PHOTOS

    val kept: List<StackInput> get() = inputs.filter { it.uri !in leftOut }
    val raw get() = make == Make.Stack && kept.any { it.isRaw }
    val inputError get() = if (make == Make.Stack) fileTypeError(kept) else null
    val keptMb: Double get() = kept.sumOf { sizes[it.uri] ?: 0L } / 1e6

    private fun keep(uri: Uri) {
        quietly { resolver.takePersistableUriPermission(uri, Intent.FLAG_GRANT_READ_URI_PERMISSION) }
    }

    /** Every photo of the chosen type in the folder, in name order. */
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
                        val jpeg = mime == "image/jpeg" || name.lowercase().let { it.endsWith(".jpg") || it.endsWith(".jpeg") }
                        if (jpeg || (make == Make.Stack && rawPhoto(name))) {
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
                // Keep JPEG folder stacks as before on cards with both formats.
                val jpegs = found.filterNot { rawPhoto(it.name) }
                setInputs(jpegs.ifEmpty { found }, bytes, listOf(tree))
                otherFiles = others + found.size - inputs.size
                listing = false
            }
        }
    }

    /** The chosen files, in name order. */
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
                if (make == Make.Stack && fileTypeError(listOf(StackInput(uri, name))) != null) {
                    quietly {
                        when (resolver.getType(uri)) {
                            "image/jpeg" -> name += ".jpg"
                            "image/x-adobe-dng", "image/dng" -> name += ".dng"
                            "image/x-sony-arw" -> name += ".arw"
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
        updateFormat()
        thumbnails.clear()
    }

    private fun release(uris: Collection<Uri>) = uris.forEach {
        quietly { resolver.releasePersistableUriPermission(it, Intent.FLAG_GRANT_READ_URI_PERMISSION) }
    }

    fun toggle(input: StackInput) {
        leftOut = if (input.uri in leftOut) leftOut - input.uri else leftOut + input.uri
        updateFormat()
    }

    fun keepAll() {
        leftOut = emptySet()
        updateFormat()
    }

    /** Back to choosing photos. */
    fun chooseAgain() {
        setInputs(emptyList(), emptyMap(), emptyList())
        otherFiles = 0
    }

    fun chooseKind(kind: String) {
        mode = kind
        updateFormat()
    }

    private fun updateFormat() {
        // A few raw files are most likely a bracket, and many of them a night sky.
        if (raw && mode !in rawKinds) mode = if (kept.size < 10) "hdr" else NIGHT
        if (format == "dng" && !(raw && mode == "hdr")) format = "jpeg"
    }

    /** Starts the job; it takes over the permissions to read the photos. */
    fun start() {
        val edit = prefs.edit().putString(modeKey, mode).putFloat("comet_length", cometLength)
        if (make != Make.TimeLapse && format != "dng") edit.putString("format", format)
        if (canLineUp) edit.putBoolean("line_up", lineUp)
        if (make != Make.Stack) edit.putInt("video_short_side", videoShortSide).putInt("video_fps", videoFps)
        if (make == Make.Both) edit.putBoolean("plain_video", plainVideo)
        edit.apply()
        val spec = when (make) {
            Make.Stack -> StackSpec(mode, cometLength, format, kept, grants, lineUp = canLineUp && lineUp)
            Make.TimeLapse -> StackSpec(mode, cometLength, "jpeg", kept, grants, VideoSpec(videoShortSide, videoFps), timeLapse = true)
            Make.Both -> StackSpec(mode, cometLength, format, kept, grants, VideoSpec(videoShortSide, videoFps, videoIsPlain), lineUp = canLineUp && lineUp)
        }
        StackJob.start(getApplication(), spec)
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

    companion object {
        /** Photos to start with, from the adb test hook in a debug build; taken by the next screen. */
        @Volatile var preset: List<Uri>? = null
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun NewStackScreen(nav: Navigator, make: Make) {
    val vm = viewModel(key = "new/${make.name}") {
        NewStackViewModel(checkNotNull(this[ViewModelProvider.AndroidViewModelFactory.APPLICATION_KEY]), make)
    }
    val context = LocalContext.current
    LaunchedEffect(Unit) {
        NewStackViewModel.preset?.let {
            NewStackViewModel.preset = null
            vm.chooseFiles(it)
        }
    }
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
    val canGoOn = vm.kept.size >= 2 && !vm.listing && vm.inputError == null
    // The kind is chosen on the second step: from there on, too many photos for it stop the job.
    val tooMany = vm.step >= 1 && vm.tooMany

    Scaffold(
        topBar = {
            Column {
                val title = when (make) {
                    Make.Stack -> R.string.new_stack
                    Make.TimeLapse -> R.string.new_time_lapse
                    Make.Both -> R.string.new_both
                }
                BackBar(stringResource(title), onBack = close, icon = AppIcons.Close, iconDescription = stringResource(R.string.close))
                Steps(vm.stepTitles, vm.step, enabled = canGoOn) { vm.step = it }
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
                        OutlinedButton(onClick = { vm.step-- }, modifier = Modifier.height(56.dp)) { Text(stringResource(R.string.back)) }
                    }
                    val last = vm.step == vm.stepTitles.lastIndex
                    Button(
                        enabled = canGoOn && !tooMany,
                        onClick = { if (last) startStacking() else vm.step++ },
                        modifier = Modifier.weight(1f).height(56.dp),
                    ) {
                        Text(
                            when {
                                tooMany -> stringResource(R.string.up_to_photos_for_this, StackJob.MAX_MEDIAN_PHOTOS)
                                last && make == Make.TimeLapse -> stringResource(R.string.make_time_lapse)
                                last && make == Make.Both -> stringResource(R.string.make_both)
                                last -> pluralStringResource(R.plurals.stack_photos, vm.kept.size, vm.kept.size)
                                vm.inputs.isEmpty() || canGoOn -> stringResource(R.string.next)
                                else -> stringResource(R.string.keep_at_least_2)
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
                0 -> PhotosStep(vm, onFolder = { folderPicker.launch(null) }, onFiles = { filePicker.launch(arrayOf(if (make == Make.Stack) "*/*" else "image/jpeg")) })
                1 -> KindStep(vm)
                else -> if (make == Make.TimeLapse) VideoStep(vm) else SaveStep(vm)
            }
        }
    }
}

/** The steps, the current one lit; tapping a step goes to it once photos are chosen. */
@Composable
private fun Steps(stepTitles: List<Int>, current: Int, enabled: Boolean, onStep: (Int) -> Unit) {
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
                        Icon(AppIcons.Check, null, Modifier.size(16.dp), tint = MaterialTheme.colorScheme.onPrimary)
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
                    stringResource(title),
                    style = MaterialTheme.typography.labelLarge,
                    color = if (i == current) MaterialTheme.colorScheme.onSurface else MaterialTheme.colorScheme.onSurfaceVariant,
                    fontWeight = if (i == current) FontWeight.SemiBold else FontWeight.Normal,
                    // Some languages' step names are long: one line, cut short if need be.
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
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
            Text(stringResource(R.string.reading_folder))
        }
        vm.inputs.isEmpty() -> ChooseSource(vm.otherFiles, onFolder, onFiles, vm.make == Make.Stack)
        else -> PhotoGrid(vm)
    }
}

@Composable
private fun ChooseSource(otherFiles: Int, onFolder: () -> Unit, onFiles: () -> Unit, stack: Boolean) {
    LazyColumn(contentPadding = PaddingValues(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        item {
            Text(stringResource(R.string.choose_photos), style = MaterialTheme.typography.headlineSmall)
            Spacer(Modifier.height(4.dp))
            Text(
                stringResource(R.string.choose_photos_text).let { if (stack) sentences(it, stringResource(R.string.raw_files)) else it },
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        item {
            BigChoice(AppIcons.Folder, stringResource(R.string.a_folder), stringResource(R.string.a_folder_text), onFolder)
        }
        item {
            BigChoice(AppIcons.Photos, stringResource(R.string.some_photos), stringResource(R.string.some_photos_text), onFiles)
        }
        if (otherFiles > 0) {
            item { Text(stringResource(if (stack) R.string.file_types else R.string.folder_no_jpegs), color = MaterialTheme.colorScheme.tertiary) }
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
            Icon(AppIcons.ChevronRight, null)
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
                            stringResource(R.string.first_to_last, vm.inputs.first().name, vm.inputs.last().name),
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                    TextButton(onClick = vm::chooseAgain) { Text(stringResource(R.string.choose_again)) }
                }
                vm.inputError?.let { Text(stringResource(it), color = MaterialTheme.colorScheme.error) }
                if (vm.otherFiles > 0) {
                    Text(
                        pluralStringResource(R.plurals.other_files_left_out, vm.otherFiles, vm.otherFiles),
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
                // The same height either way, so the photos do not jump when the first is left out.
                Row(Modifier.heightIn(min = 48.dp), verticalAlignment = Alignment.CenterVertically) {
                    if (vm.leftOut.isEmpty()) {
                        Text(
                            stringResource(R.string.tap_to_leave_out),
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    } else {
                        Text(
                            pluralStringResource(R.plurals.left_out, vm.leftOut.size, vm.leftOut.size),
                            style = MaterialTheme.typography.bodyMedium,
                            color = MaterialTheme.colorScheme.tertiary,
                            modifier = Modifier.weight(1f),
                        )
                        TextButton(onClick = vm::keepAll) { Text(stringResource(R.string.keep_all)) }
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
            .clickable(onClickLabel = stringResource(if (left) R.string.keep_this_photo else R.string.leave_this_photo_out), onClick = onClick),
    ) {
        if (thumb == null && input.isRaw) {
            Text(input.name, Modifier.align(Alignment.Center), style = MaterialTheme.typography.labelSmall)
        }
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
            ) { Icon(AppIcons.Close, stringResource(R.string.left_out_mark), Modifier.size(18.dp), tint = MaterialTheme.colorScheme.onTertiary) }
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun KindStep(vm: NewStackViewModel) {
    LazyColumn(contentPadding = PaddingValues(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        item { Text(stringResource(if (vm.timeLapse) R.string.style else R.string.what_to_make), style = MaterialTheme.typography.headlineSmall) }
        vm.kinds.filter { !vm.raw || it.mode in rawKinds }.forEach { kind ->
            item(key = kind.mode) {
                val selected = vm.mode == kind.mode
                ChoiceCard(selected, onClick = { vm.chooseKind(kind.mode) }) {
                    Row(horizontalArrangement = Arrangement.spacedBy(16.dp), verticalAlignment = Alignment.CenterVertically) {
                        KindIllustration(kind.mode, Modifier.size(width = 120.dp, height = 80.dp).clip(RoundedCornerShape(10.dp)))
                        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                            Text(stringResource(kind.title), style = MaterialTheme.typography.titleMedium)
                            Text(kindDescription(kind), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        }
                    }
                    if ((kind.mode == "median" || kind.mode == NIGHT) && vm.kept.size > StackJob.MAX_MEDIAN_PHOTOS) {
                        Spacer(Modifier.height(8.dp))
                        Text(
                            pluralStringResource(R.plurals.median_too_many, vm.kept.size, vm.kept.size),
                            style = MaterialTheme.typography.bodyMedium,
                            color = MaterialTheme.colorScheme.tertiary,
                        )
                    }
                    if (selected && vm.canLineUp) {
                        Spacer(Modifier.height(12.dp))
                        Row(
                            Modifier.toggleable(vm.lineUp, role = Role.Switch) { vm.lineUp = it },
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(12.dp),
                        ) {
                            Column(Modifier.weight(1f)) {
                                Text(stringResource(R.string.line_up), style = MaterialTheme.typography.bodyLarge)
                                Text(
                                    stringResource(R.string.line_up_text),
                                    style = MaterialTheme.typography.bodySmall,
                                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                                )
                            }
                            Switch(vm.lineUp, onCheckedChange = null)
                        }
                    }
                    if (selected && kind.mode == "comet") {
                        Spacer(Modifier.height(12.dp))
                        val length = vm.cometLength.roundToInt()
                        Text(pluralStringResource(R.plurals.trails_fade_over, length, length), style = MaterialTheme.typography.bodyMedium)
                        val slider = remember { SliderState(vm.cometLength, 0, 5f..200f) }
                        Slider(slider, onValueChange = {
                            slider.value = it
                            vm.cometLength = it
                        })
                        Text(
                            pluralStringResource(R.plurals.longer_trails, vm.kept.size, vm.kept.size),
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                }
            }
        }
    }
}

/** The picture's format, and for both, the video. */
@Composable
private fun SaveStep(vm: NewStackViewModel) {
    val both = vm.make == Make.Both
    LazyColumn(contentPadding = PaddingValues(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        item { Text(stringResource(if (both) R.string.picture else R.string.save_as), style = MaterialTheme.typography.headlineSmall) }
        item {
            ChoiceCard(vm.format == "jpeg", onClick = { vm.format = "jpeg" }) {
                Text(stringResource(R.string.jpeg), style = MaterialTheme.typography.titleMedium)
                Text(
                    stringResource(R.string.jpeg_text),
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
        item {
            ChoiceCard(vm.format == "tiff", onClick = { vm.format = "tiff" }) {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text(stringResource(R.string.tiff), style = MaterialTheme.typography.titleMedium)
                    if (vm.mode == "mean" || vm.mode == "median") {
                        Text(
                            stringResource(R.string.best_for_average),
                            style = MaterialTheme.typography.labelMedium,
                            color = MaterialTheme.colorScheme.onTertiaryContainer,
                            modifier = Modifier.clip(RoundedCornerShape(6.dp)).background(MaterialTheme.colorScheme.tertiaryContainer)
                                .padding(horizontal = 6.dp, vertical = 2.dp),
                        )
                    }
                }
                Text(
                    stringResource(R.string.tiff_text),
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
        if (vm.raw && vm.mode == "hdr") {
            item {
                ChoiceCard(vm.format == "dng", onClick = { vm.format = "dng" }) {
                    Text(stringResource(R.string.hdr_dng), style = MaterialTheme.typography.titleMedium)
                    Text(stringResource(R.string.hdr_dng_text), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
            }
        }
        if (both) {
            item { Text(stringResource(R.string.video), style = MaterialTheme.typography.headlineSmall, modifier = Modifier.padding(top = 12.dp)) }
            val style = buildingUp(vm.mode)
            item {
                ChoiceCard(vm.videoIsPlain, onClick = { vm.plainVideo = true }) {
                    Text(stringResource(R.string.plain_time_lapse), style = MaterialTheme.typography.titleMedium)
                    Text(
                        stringResource(R.string.style_plain_text).let { if (style == null) sentences(it, stringResource(R.string.plain_only)) else it },
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
            if (style != null) {
                item {
                    ChoiceCard(!vm.videoIsPlain, onClick = { vm.plainVideo = false }) {
                        Text(stringResource(style.title), style = MaterialTheme.typography.titleMedium)
                        Text(kindDescription(style), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                }
            }
            item { VideoSettings(vm) }
        }
        item {
            val tiff = vm.format == "tiff"
            val what = modeTitle(vm.mode)
            val chosen = photos(vm.kept.size)
            val summary = if (vm.format == "dng") {
                stringResource(R.string.hdr_save_dng, what, chosen)
            } else if (both) {
                stringResource(if (tiff) R.string.save_summary_tiff_video else R.string.save_summary_jpeg_video, what, chosen, videoSummary(vm))
            } else {
                stringResource(if (tiff) R.string.save_summary_tiff else R.string.save_summary_jpeg, what, chosen)
            }
            Text(
                sentences(summary, stringResource(R.string.carries_on)),
                style = MaterialTheme.typography.bodyMedium,
                modifier = Modifier.padding(top = 8.dp),
            )
        }
    }
}

@Composable
private fun VideoStep(vm: NewStackViewModel) {
    LazyColumn(contentPadding = PaddingValues(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        item { Text(stringResource(R.string.video), style = MaterialTheme.typography.headlineSmall) }
        item { VideoSettings(vm) }
        item {
            Text(
                sentences(stringResource(R.string.video_summary_sentence, videoSize(vm), vm.videoFps), stringResource(R.string.carries_on)),
                style = MaterialTheme.typography.bodyMedium,
                modifier = Modifier.padding(top = 8.dp),
            )
        }
    }
}

/** The video's size and frame rate, and how long it will be. */
@Composable
private fun VideoSettings(vm: NewStackViewModel) {
    Card(Modifier.fillMaxWidth()) {
        Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
            Text(stringResource(R.string.size), style = MaterialTheme.typography.titleMedium)
            Choices(listOf(2160 to stringResource(R.string.size_4k), 1080 to stringResource(R.string.size_hd)), vm.videoShortSide) { vm.videoShortSide = it }
            Text(stringResource(R.string.frames_per_second), style = MaterialTheme.typography.titleMedium, modifier = Modifier.padding(top = 4.dp))
            Choices(listOf(24, 30, 60).map { it to stringResource(R.string.fps, it) }, vm.videoFps) { vm.videoFps = it }
            val hold = vm.holdSeconds
            val n = vm.kept.size
            val seconds = n.toDouble() / vm.videoFps
            Text(
                sentences(
                    if (hold > 0) pluralStringResource(R.plurals.video_length_hold, n, n, seconds, hold) else pluralStringResource(R.plurals.video_length, n, n, seconds),
                    stringResource(R.string.video_one_go),
                ),
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }
}

@Composable
private fun videoSize(vm: NewStackViewModel) = stringResource(if (vm.videoShortSide == 2160) R.string.size_4k else R.string.size_hd_short)

@Composable
private fun videoSummary(vm: NewStackViewModel) = stringResource(R.string.video_summary, videoSize(vm), vm.videoFps)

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
        // As wide as the card, so the tick is at its corner even when the text is short.
        Box(Modifier.fillMaxWidth()) {
            Column(Modifier.padding(16.dp).padding(end = if (selected) 24.dp else 0.dp)) { content() }
            if (selected) {
                Box(
                    Modifier.align(Alignment.TopEnd).padding(10.dp).size(22.dp).clip(CircleShape).background(MaterialTheme.colorScheme.primary),
                    contentAlignment = Alignment.Center,
                ) { Icon(AppIcons.Check, stringResource(R.string.chosen), Modifier.size(16.dp), tint = MaterialTheme.colorScheme.onPrimary) }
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
