package io.github.jingbiaomei.nightstack

import androidx.compose.foundation.Image
import androidx.compose.foundation.background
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
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyGridScope
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExtendedFloatingActionButton
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlin.math.roundToInt

/** The stacks made so far, the one being made, and the way to start a new one. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun HomeScreen(nav: Navigator) {
    val context = LocalContext.current
    val state by StackJob.state.collectAsState()
    val entries by History.entries.collectAsState()
    var unfinished by remember { mutableStateOf<Pair<StackSpec, Int>?>(null) }
    var checked by remember { mutableIntStateOf(0) }
    // Until the list is read, show neither it nor the welcome.
    var loaded by remember { mutableStateOf(false) }
    val running = state is StackState.Running
    LaunchedEffect(running, checked) {
        withContext(Dispatchers.IO) { History.load(context) }
        loaded = true
        withContext(Dispatchers.IO) {
            History.prune(context)
            unfinished = if (running) null else StackJob.unfinished(context)
        }
    }

    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text("NightStack") },
                actions = { IconButton(onClick = { nav.go(Screen.Settings) }) { Icon(NightIcons.Settings, "Settings") } },
            )
        },
        floatingActionButton = {
            if (!running) {
                ExtendedFloatingActionButton(
                    onClick = { nav.go(Screen.NewStack) },
                    icon = { Icon(NightIcons.Add, null) },
                    text = { Text("New stack") },
                )
            }
        },
    ) { padding ->
        LazyVerticalGrid(
            columns = GridCells.Adaptive(160.dp),
            modifier = Modifier.fillMaxSize(),
            contentPadding = PaddingValues(
                start = 16.dp,
                end = 16.dp,
                top = padding.calculateTopPadding() + 8.dp,
                bottom = padding.calculateBottomPadding() + 96.dp,
            ),
            horizontalArrangement = Arrangement.spacedBy(12.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            when (val s = state) {
                is StackState.Running -> wide("running") { RunningCard(s) { nav.go(Screen.Job) } }
                is StackState.Failed -> wide("failed") {
                    Section("Stacking failed") {
                        Text(s.message)
                        TextButton(onClick = StackJob::reset) { Text("OK") }
                    }
                }
                else -> Unit
            }
            unfinished?.let { (spec, done) ->
                wide("unfinished") {
                    UnfinishedCard(
                        spec,
                        done,
                        onResume = {
                            StackJob.resume(context)
                            nav.go(Screen.Job)
                        },
                        onDiscard = {
                            StackJob.discard(context)
                            checked++
                        },
                    )
                }
            }
            if (entries.isEmpty()) {
                if (!running && loaded) wide("empty") { Welcome() }
            } else {
                wide("heading") {
                    Text(
                        "Your stacks",
                        style = MaterialTheme.typography.titleMedium,
                        modifier = Modifier.padding(top = 8.dp),
                    )
                }
                items(entries, key = { it.id }) { entry -> HistoryCard(entry) { nav.go(Screen.Viewer(entry.id)) } }
            }
        }
    }
}

private fun LazyGridScope.wide(key: String, content: @Composable () -> Unit) =
    item(key = key, span = { GridItemSpan(maxLineSpan) }) { content() }

@Composable
private fun RunningCard(s: StackState.Running, onClick: () -> Unit) {
    Card(onClick = onClick, colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.primaryContainer)) {
        Row(Modifier.padding(12.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            Box(Modifier.size(width = 96.dp, height = 64.dp).clip(RoundedCornerShape(8.dp)).background(Color.Black)) {
                s.preview?.let {
                    Image(it.asImageBitmap(), null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop)
                } ?: KindIllustration(s.mode, Modifier.fillMaxSize())
            }
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Text(
                    StackJob.modeTitle(s.mode) + if (s.saving) ": saving" else ": stacking",
                    style = MaterialTheme.typography.titleSmall,
                )
                if (s.saving) {
                    LinearProgressIndicator(Modifier.fillMaxWidth())
                } else {
                    LinearProgressIndicator(progress = { s.fraction }, modifier = Modifier.fillMaxWidth())
                }
                Text("${s.done} of ${photos(s.total)}" + (s.secondsLeft?.let { " · about ${duration(it)} left" } ?: ""), style = MaterialTheme.typography.bodySmall)
            }
            Icon(NightIcons.ChevronRight, "Watch")
        }
    }
}

@Composable
private fun UnfinishedCard(spec: StackSpec, done: Int, onResume: () -> Unit, onDiscard: () -> Unit) {
    Section("Unfinished stack") {
        val what = "${StackJob.modeTitle(spec.mode)} of ${photos(spec.inputs.size)}"
        Text(
            if (spec.video != null || done == 0) {
                what + (if (spec.video != null) " with a video" else "") + ": the app was stopped before it finished." +
                    (if (spec.video != null) " A video is made in one go, so it starts again." else "")
            } else {
                "$what: $done done when the app was stopped."
            },
        )
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Button(onClick = onResume) { Text(if (spec.video != null || done == 0) "Start again" else "Carry on") }
            TextButton(onClick = onDiscard) { Text("Discard") }
        }
    }
}

@Composable
private fun Welcome() {
    Column(
        Modifier.fillMaxWidth().padding(top = 8.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        KindIllustration("lighten", Modifier.fillMaxWidth().aspectRatio(3f / 2f).clip(RoundedCornerShape(16.dp)))
        Spacer(Modifier.height(4.dp))
        Text("Many photos, one picture", style = MaterialTheme.typography.titleLarge, textAlign = TextAlign.Center)
        Text(
            "Shoot a sequence from a tripod, one photo after another, and copy the JPEGs to this phone. " +
                "NightStack stacks them into one picture: trails of stars, car lights or planes, or an average " +
                "with less noise and silky water and clouds. It can also make a video of the stack building up. " +
                "Everything stays on this phone.",
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            textAlign = TextAlign.Center,
        )
        Text(
            "Tap New stack to start. Your stacks will show up here.",
            style = MaterialTheme.typography.bodyMedium,
            textAlign = TextAlign.Center,
        )
    }
}

@Composable
private fun HistoryCard(entry: HistoryEntry, onClick: () -> Unit) {
    val context = LocalContext.current
    val thumb by produceState(History.cachedThumbnail(entry.id), entry.id) {
        if (value == null) value = withContext(Dispatchers.IO) { History.thumbnail(context, entry.id) }
    }
    Card(onClick = onClick) {
        Box(Modifier.fillMaxWidth().aspectRatio(3f / 2f).background(Color.Black)) {
            thumb?.let { Image(it.asImageBitmap(), null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop) }
                ?: KindIllustration(entry.mode, Modifier.fillMaxSize())
            Row(
                Modifier.align(Alignment.TopEnd).padding(6.dp),
                horizontalArrangement = Arrangement.spacedBy(4.dp),
            ) {
                if (entry.isTiff) Badge { Text("TIFF", style = MaterialTheme.typography.labelSmall) }
                if (entry.video != null) Badge { Icon(NightIcons.Video, "With a video", Modifier.size(14.dp)) }
            }
        }
        Column(Modifier.padding(horizontal = 12.dp, vertical = 8.dp)) {
            Text(StackJob.modeTitle(entry.mode), style = MaterialTheme.typography.titleSmall)
            Text(
                "${photos(entry.frames)} · ${dateTime(context, entry.finished)}",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                maxLines = 1,
            )
        }
    }
}

@Composable
private fun Badge(content: @Composable () -> Unit) {
    Box(
        Modifier.clip(RoundedCornerShape(6.dp)).background(Color(0xB0000000)).padding(horizontal = 6.dp, vertical = 2.dp),
        contentAlignment = Alignment.Center,
    ) { CompositionLocalProvider(LocalContentColor provides Color.White) { content() } }
}

/** How far the stacking has got, from 0 to 1. */
internal val StackState.Running.fraction get() = if (total > 0) done.toFloat() / total else 0f

/** About how long the rest will take; null until there is a rate to go by. */
internal val StackState.Running.secondsLeft: Double?
    get() = if (framesPerSecond > 0 && !saving) ((total - done) / framesPerSecond).roundToInt().toDouble() else null
