package io.github.jingbiaomei.nightstack

import android.app.Activity
import android.graphics.Bitmap
import android.provider.MediaStore
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.IntentSenderRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlin.math.roundToInt

/**
 * A finished stack, filling the screen: pinch or double-tap to zoom, tap to hide the controls.
 * From here it can be opened in another app, shared or deleted.
 */
@Composable
fun ViewerScreen(nav: Navigator, id: String) {
    val context = LocalContext.current
    val entries by History.entries.collectAsState()
    val entry = entries.firstOrNull { it.id == id }
    if (entry == null) {
        // Deleted, or gone from the gallery.
        LaunchedEffect(Unit) { if (nav.current == Screen.Viewer(id)) nav.back() }
        return
    }
    var bitmap by remember(id) { mutableStateOf<Bitmap?>(null) }
    var full by remember(id) { mutableStateOf(false) }
    LaunchedEffect(id) {
        withContext(Dispatchers.IO) { History.preview(context, id) }?.let { bitmap = it }
        withContext(Dispatchers.IO) { History.picture(context, entry) }?.let { bitmap = it }
        full = true
    }
    var controls by remember { mutableStateOf(true) }
    var details by remember { mutableStateOf(false) }
    val deleter = rememberLauncherForActivityResult(ActivityResultContracts.StartIntentSenderForResult()) {
        if (it.resultCode == Activity.RESULT_OK) History.remove(context, id)
    }
    val delete = {
        val uris = listOfNotNull(entry.picture.uri, entry.video?.uri)
        try {
            val request = MediaStore.createDeleteRequest(context.contentResolver, uris)
            deleter.launch(IntentSenderRequest.Builder(request.intentSender).build())
        } catch (_: Exception) {
            // Already gone from the gallery: just forget it.
            History.remove(context, id)
        }
    }

    BlackScreen {
        Box(Modifier.fillMaxSize().background(Color.Black)) {
            val shown = bitmap
            if (shown != null) {
                val image = remember(shown) { shown.asImageBitmap() }
                ZoomableImage(image, StackJob.modeTitle(entry.mode), onTap = { controls = !controls })
            } else if (!full) {
                CircularProgressIndicator(Modifier.align(Alignment.Center))
            } else {
                Text("This picture cannot be shown.", Modifier.align(Alignment.Center), color = Color.White)
            }

            AnimatedVisibility(controls, Modifier.align(Alignment.TopCenter), enter = fadeIn(), exit = fadeOut()) {
                Row(
                    Modifier.fillMaxWidth().background(Color(0x99000000)).statusBarsPadding().padding(4.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    IconButton(onClick = nav::back) { Icon(NightIcons.Back, "Back", tint = Color.White) }
                    Column(Modifier.weight(1f)) {
                        Text(StackJob.modeTitle(entry.mode), style = MaterialTheme.typography.titleMedium, color = Color.White)
                        Text(dateTime(context, entry.finished), style = MaterialTheme.typography.bodySmall, color = Color(0xFFC5CBE0))
                    }
                    IconButton(onClick = delete) { Icon(NightIcons.Delete, "Delete", tint = Color.White) }
                }
            }

            AnimatedVisibility(controls, Modifier.align(Alignment.BottomCenter), enter = fadeIn(), exit = fadeOut()) {
                Surface(
                    Modifier.fillMaxWidth(),
                    color = MaterialTheme.colorScheme.surfaceContainer.copy(alpha = 0.94f),
                    shape = RoundedCornerShape(topStart = 20.dp, topEnd = 20.dp),
                ) {
                    Column(Modifier.navigationBarsPadding().padding(20.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                        Text(summary(entry), style = MaterialTheme.typography.titleSmall)
                        Text(
                            entry.picture.location,
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                        entry.video?.let {
                            Text("Video: ${it.location}", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        }
                        entry.videoNote?.let { Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.tertiary) }
                        if (entry.isTiff) {
                            Text(
                                "Shown from a preview: most galleries cannot show a 16-bit TIFF. Open it in an editor such as Lightroom.",
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                        }
                        if (entry.skipped.isNotEmpty()) {
                            Text(
                                "${photos(entry.skipped.size)} skipped" + if (details) "" else " (show)",
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.tertiary,
                                modifier = Modifier.clickable { details = !details },
                            )
                            if (details) {
                                entry.skipped.take(8).forEach {
                                    Text("${it.name}: ${it.reason}", style = MaterialTheme.typography.bodySmall)
                                }
                                if (entry.skipped.size > 8) Text("and ${entry.skipped.size - 8} more", style = MaterialTheme.typography.bodySmall)
                            }
                        }
                        Row(
                            Modifier.fillMaxWidth().padding(top = 8.dp),
                            horizontalArrangement = Arrangement.spacedBy(8.dp),
                        ) {
                            Button(onClick = { openFile(context, entry.picture) }, modifier = Modifier.weight(1f)) {
                                Icon(NightIcons.Open, null)
                                Text("  Open")
                            }
                            FilledTonalButton(onClick = { shareFile(context, entry.picture) }, modifier = Modifier.weight(1f)) {
                                Icon(NightIcons.Share, null)
                                Text("  Share")
                            }
                            entry.video?.let { video ->
                                FilledTonalButton(onClick = { openFile(context, video) }, modifier = Modifier.weight(1f)) {
                                    Icon(NightIcons.Play, null)
                                    Text("  Video")
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

private fun summary(entry: HistoryEntry): String {
    val what = StackJob.modeTitle(entry.mode) +
        (if (entry.mode == "comet") ", fading over ${photos(entry.cometLength.roundToInt())}" else "")
    return "$what · ${photos(entry.frames)} in ${duration(entry.seconds)}"
}
