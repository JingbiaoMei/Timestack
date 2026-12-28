package io.github.jingbiaomei.timestack

import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxHeight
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
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlin.math.roundToInt
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource

/** The ways to start a stack or a time lapse, the one being made, and those made so far. */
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
                title = { Text(stringResource(R.string.app_name)) },
                actions = { IconButton(onClick = { nav.go(Screen.Settings) }) { Icon(AppIcons.Settings, stringResource(R.string.settings)) } },
            )
        },
    ) { padding ->
        LazyVerticalGrid(
            columns = GridCells.Adaptive(160.dp),
            modifier = Modifier.fillMaxSize(),
            contentPadding = PaddingValues(
                start = 16.dp,
                end = 16.dp,
                top = padding.calculateTopPadding() + 8.dp,
                bottom = padding.calculateBottomPadding() + 16.dp,
            ),
            horizontalArrangement = Arrangement.spacedBy(12.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            when (val s = state) {
                is StackState.Running -> wide("running") { RunningCard(s) { nav.go(Screen.Job) } }
                is StackState.Failed -> wide("failed") {
                    Section(stringResource(R.string.not_finished)) {
                        Text(s.message)
                        TextButton(onClick = StackJob::reset) { Text(stringResource(R.string.ok)) }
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
            wide("start") {
                // Only one runs at a time.
                Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                    Row(Modifier.height(IntrinsicSize.Min), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                        val start = Modifier.weight(1f).fillMaxHeight()
                        StartCard("lighten", stringResource(R.string.home_stack), stringResource(R.string.home_stack_text), !running, start) {
                            nav.go(Screen.New(Make.Stack))
                        }
                        StartCard("latest", stringResource(R.string.home_time_lapse), stringResource(R.string.home_time_lapse_text), !running, start) {
                            nav.go(Screen.New(Make.TimeLapse))
                        }
                    }
                    WideStartCard("both", stringResource(R.string.home_both), stringResource(R.string.home_both_text), !running) {
                        nav.go(Screen.New(Make.Both))
                    }
                }
            }
            if (entries.isEmpty()) {
                if (!running && loaded) {
                    wide("empty") {
                        Text(
                            stringResource(R.string.home_empty),
                            style = MaterialTheme.typography.bodyMedium,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            textAlign = TextAlign.Center,
                            modifier = Modifier.fillMaxWidth().padding(top = 24.dp),
                        )
                    }
                }
            } else {
                wide("heading") {
                    Text(
                        stringResource(R.string.home_recent),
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

/** A big button to start something new, with a drawing of what it makes. */
@Composable
private fun StartCard(mode: String, title: String, text: String, enabled: Boolean, modifier: Modifier, onClick: () -> Unit) {
    Card(onClick = onClick, enabled = enabled, modifier = modifier.alpha(if (enabled) 1f else 0.5f)) {
        KindIllustration(mode, Modifier.fillMaxWidth().aspectRatio(16f / 9f))
        Column(Modifier.padding(horizontal = 14.dp, vertical = 10.dp)) {
            Text(title, style = MaterialTheme.typography.titleMedium)
            Text(text, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
    }
}

/** [StartCard] across the screen, its drawing at the side. */
@Composable
private fun WideStartCard(mode: String, title: String, text: String, enabled: Boolean, onClick: () -> Unit) {
    Card(onClick = onClick, enabled = enabled, modifier = Modifier.fillMaxWidth().alpha(if (enabled) 1f else 0.5f)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            KindIllustration(mode, Modifier.width(128.dp).aspectRatio(16f / 9f))
            Column(Modifier.weight(1f).padding(horizontal = 14.dp, vertical = 10.dp)) {
                Text(title, style = MaterialTheme.typography.titleMedium)
                Text(text, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
    }
}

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
                val what = title(s.mode, s.make)
                Text(if (s.saving) stringResource(R.string.home_running_saving, what) else what, style = MaterialTheme.typography.titleSmall)
                val finishing = s.finishing
                if (s.saving) {
                    LinearProgressIndicator(Modifier.fillMaxWidth())
                } else {
                    LinearProgressIndicator(progress = { finishing ?: s.fraction }, modifier = Modifier.fillMaxWidth())
                }
                Text(
                    if (finishing != null) {
                        stringResource(R.string.comparing_percent, (finishing * 100).toInt())
                    } else {
                        pluralStringResource(R.plurals.done_of_photos, s.total, s.done, s.total) +
                            (s.secondsLeft?.let { " · " + stringResource(R.string.about_left, duration(it)) } ?: "")
                    },
                    style = MaterialTheme.typography.bodySmall,
                )
            }
            Icon(AppIcons.ChevronRight, stringResource(R.string.home_watch))
        }
    }
}

@Composable
private fun UnfinishedCard(spec: StackSpec, done: Int, onResume: () -> Unit, onDiscard: () -> Unit) {
    val heading = when (spec.make) {
        Make.Stack -> R.string.unfinished_stack
        Make.TimeLapse -> R.string.unfinished_time_lapse
        Make.Both -> R.string.unfinished_both
    }
    Section(stringResource(heading)) {
        val what = title(spec.mode, spec.make)
        val chosen = photos(spec.inputs.size)
        Text(
            when {
                spec.video != null -> stringResource(R.string.unfinished_stopped_video, what, chosen)
                done == 0 -> stringResource(R.string.unfinished_stopped, what, chosen)
                else -> stringResource(R.string.unfinished_done, what, chosen, done)
            },
        )
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Button(onClick = onResume) { Text(stringResource(if (spec.video != null || done == 0) R.string.start_again else R.string.carry_on)) }
            TextButton(onClick = onDiscard) { Text(stringResource(R.string.discard)) }
        }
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
                if (entry.isTiff || entry.isDng) Badge { Text(if (entry.isDng) "DNG" else "TIFF", style = MaterialTheme.typography.labelSmall) }
                if (entry.video != null) Badge { Icon(AppIcons.Video, stringResource(R.string.with_video), Modifier.size(14.dp)) }
            }
        }
        Column(Modifier.padding(horizontal = 12.dp, vertical = 8.dp)) {
            Text(title(entry.mode, entry.make), style = MaterialTheme.typography.titleSmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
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
    get() = if (framesPerSecond > 0 && !saving && finishing == null) ((total - done) / framesPerSecond).roundToInt().toDouble() else null
