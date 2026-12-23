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
            ZoomableImage(image, if (s.make == Make.TimeLapse) "The video so far" else "The stack so far", Modifier.padding(bottom = 140.dp))
        } else {
            Column(
                Modifier.fillMaxSize().padding(bottom = 140.dp),
                verticalArrangement = Arrangement.Center,
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                CircularProgressIndicator()
                Spacer(Modifier.height(16.dp))
                Text("Reading the first photos...", color = Color.White)
            }
        }
        Row(
            Modifier.fillMaxWidth().background(Color(0x99000000)).statusBarsPadding().padding(4.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            IconButton(onClick = onHome) { Icon(AppIcons.Back, "Back to the list (it carries on)", tint = Color.White) }
            Text(
                if (s.saving) "Saving" else s.title,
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
                if (s.saving) {
                    Text("Saving the result...", style = MaterialTheme.typography.titleMedium)
                    LinearProgressIndicator(Modifier.fillMaxWidth())
                } else {
                    Row(verticalAlignment = Alignment.Bottom) {
                        Text("${s.done} of ${photos(s.total)}", style = MaterialTheme.typography.titleMedium, modifier = Modifier.weight(1f))
                        s.secondsLeft?.let { Text("about ${duration(it)} left", style = MaterialTheme.typography.bodyMedium) }
                    }
                    LinearProgressIndicator(progress = { s.fraction }, modifier = Modifier.fillMaxWidth().height(6.dp).clip(RoundedCornerShape(3.dp)))
                }
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(
                        (if (s.skipped > 0) "${s.skipped} skipped. " else "") + "Carries on with the screen off or in another app.",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier.weight(1f),
                    )
                    if (!s.saving) {
                        Spacer(Modifier.width(8.dp))
                        OutlinedButton(onClick = { asking = true }) { Text("Cancel") }
                    }
                }
            }
        }
    }
    if (asking) {
        AlertDialog(
            onDismissRequest = { asking = false },
            title = { Text(if (s.make == Make.TimeLapse) "Stop the time lapse?" else "Stop stacking?") },
            text = { Text("What is done so far is thrown away. The photos themselves are not touched.") },
            confirmButton = {
                TextButton(onClick = {
                    asking = false
                    StackJob.cancel()
                }) { Text("Stop") }
            },
            dismissButton = { TextButton(onClick = { asking = false }) { Text("Keep going") } },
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
        Text("Not finished", style = MaterialTheme.typography.headlineSmall, color = Color.White)
        Text(message, color = Color.White)
        Button(onClick = onOk) { Text("OK") }
    }
}
