package io.github.jingbiaomei.timestack

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.unit.dp
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource

/**
 * The stack being made, as large as the screen allows and growing as photos are added. When it is
 * done, the finished stack takes this screen's place.
 */
@Composable
fun JobScreen(nav: Navigator) {
    val state by StackJob.state.collectAsState()
    LaunchedEffect(state) {
        if (nav.current != Screen.Job) return@LaunchedEffect
        when (val s = state) {
            is StackState.Finished -> {
                nav.replace(Screen.Viewer(s.entry.id))
                StackJob.reset()
            }
            // Cancelled, or stopped by Android: the home screen offers to carry on.
            StackState.Idle -> nav.back()
            else -> Unit
        }
    }
    BlackScreen {
        Box(Modifier.fillMaxSize().background(Color.Black)) {
            when (val s = state) {
                is StackState.Running -> Running(s, onHome = nav::back)
                is StackState.Failed -> Failed(s.message, onOk = StackJob::reset)
                else -> Unit
            }
        }
    }
}

@Composable
private fun Running(s: StackState.Running, onHome: () -> Unit) {
    var asking by remember { mutableStateOf(false) }
    Box(Modifier.fillMaxSize()) {
        val preview = s.preview
        if (preview != null) {
            val image = remember(preview) { preview.asImageBitmap() }
            ZoomableImage(
                image,
                stringResource(if (s.make == Make.TimeLapse) R.string.video_so_far else R.string.stack_so_far),
                Modifier.padding(bottom = 140.dp),
            )
        } else {
            Column(
                Modifier.fillMaxSize().padding(bottom = 140.dp),
                verticalArrangement = Arrangement.Center,
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                CircularProgressIndicator()
                Spacer(Modifier.height(16.dp))
                Text(stringResource(R.string.reading_first_photos), color = Color.White)
            }
        }
        Row(
            Modifier.fillMaxWidth().background(Color(0x99000000)).statusBarsPadding().padding(4.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            IconButton(onClick = onHome) { Icon(AppIcons.Back, stringResource(R.string.back_to_list), tint = Color.White) }
            Text(
                if (s.saving) stringResource(R.string.saving) else title(s.mode, s.make),
                style = MaterialTheme.typography.titleLarge,
                color = Color.White,
            )
        }
        Surface(
            Modifier.align(Alignment.BottomCenter).fillMaxWidth(),
            color = MaterialTheme.colorScheme.surfaceContainer,
            shape = RoundedCornerShape(topStart = 20.dp, topEnd = 20.dp),
        ) {
            Column(
                Modifier.navigationBarsPadding().padding(20.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                val finishing = s.finishing
                if (s.saving) {
                    Text(stringResource(R.string.saving_result), style = MaterialTheme.typography.titleMedium)
                    LinearProgressIndicator(Modifier.fillMaxWidth())
                } else if (finishing != null) {
                    Row(verticalAlignment = Alignment.Bottom) {
                        Text(stringResource(R.string.comparing_photos), style = MaterialTheme.typography.titleMedium, modifier = Modifier.weight(1f))
                        Text(stringResource(R.string.percent, (finishing * 100).toInt()), style = MaterialTheme.typography.bodyMedium)
                    }
                    LinearProgressIndicator(progress = { finishing }, modifier = Modifier.fillMaxWidth().height(6.dp).clip(RoundedCornerShape(3.dp)))
                } else {
                    Row(verticalAlignment = Alignment.Bottom) {
                        Text(
                            pluralStringResource(R.plurals.done_of_photos, s.total, s.done, s.total),
                            style = MaterialTheme.typography.titleMedium,
                            modifier = Modifier.weight(1f),
                        )
                        s.secondsLeft?.let { Text(stringResource(R.string.about_left, duration(it)), style = MaterialTheme.typography.bodyMedium) }
                    }
                    LinearProgressIndicator(progress = { s.fraction }, modifier = Modifier.fillMaxWidth().height(6.dp).clip(RoundedCornerShape(3.dp)))
                }
                Row(verticalAlignment = Alignment.CenterVertically) {
                    val carriesOn = stringResource(R.string.carries_on_short)
                    Text(
                        if (s.skipped > 0) sentences(pluralStringResource(R.plurals.skipped, s.skipped, s.skipped), carriesOn) else carriesOn,
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier.weight(1f),
                    )
                    if (!s.saving) {
                        Spacer(Modifier.width(8.dp))
                        OutlinedButton(onClick = { asking = true }) { Text(stringResource(R.string.cancel)) }
                    }
                }
            }
        }
    }
    if (asking) {
        AlertDialog(
            onDismissRequest = { asking = false },
            title = { Text(stringResource(if (s.make == Make.TimeLapse) R.string.stop_time_lapse else R.string.stop_stacking)) },
            text = { Text(stringResource(R.string.stop_text)) },
            confirmButton = {
                TextButton(onClick = {
                    asking = false
                    StackJob.cancel()
                }) { Text(stringResource(R.string.stop)) }
            },
            dismissButton = { TextButton(onClick = { asking = false }) { Text(stringResource(R.string.keep_going)) } },
        )
    }
}

@Composable
private fun Failed(message: String, onOk: () -> Unit) {
    Column(
        Modifier.fillMaxSize().padding(24.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp, Alignment.CenterVertically),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Text(stringResource(R.string.not_finished), style = MaterialTheme.typography.headlineSmall, color = Color.White)
        Text(message, color = Color.White)
        Button(onClick = onOk) { Text(stringResource(R.string.ok)) }
    }
}
