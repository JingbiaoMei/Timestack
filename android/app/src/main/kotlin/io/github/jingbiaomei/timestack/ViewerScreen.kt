package io.github.jingbiaomei.timestack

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
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.shape.CircleShape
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
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import kotlin.math.roundToInt
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.withContext
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.width
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource

/**
 * A finished stack or time lapse, filling the screen: pinch or double-tap to zoom, tap to hide the
 * controls. From here it can be played or opened in another app, shared or deleted.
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
    var read by remember(id) { mutableStateOf(false) }
    var full by remember(id) { mutableStateOf<FullPicture?>(null) }
    LaunchedEffect(id) {
        withContext(Dispatchers.IO) { History.preview(context, id) }?.let { bitmap = it }
        withContext(Dispatchers.IO) { History.picture(context, entry) }?.let { bitmap = it }
        read = true
        val jpeg = entry.picture?.takeIf { it.mime == "image/jpeg" } ?: return@LaunchedEffect
        val opened = withContext(Dispatchers.IO) { FullPicture.open(context, jpeg.uri) } ?: return@LaunchedEffect
        full = opened
        try {
            awaitCancellation()
        } finally {
            withContext(NonCancellable + Dispatchers.IO) { opened.close() }
        }
    }
    var controls by remember { mutableStateOf(true) }
    var details by remember { mutableStateOf(false) }
    val deleter = rememberLauncherForActivityResult(ActivityResultContracts.StartIntentSenderForResult()) {
        if (it.resultCode == Activity.RESULT_OK) History.remove(context, id)
    }
    val delete = {
        val uris = listOfNotNull(entry.picture?.uri, entry.video?.uri)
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
                ZoomableImage(image, title(entry.mode, entry.make), onTap = { controls = !controls }, full = full)
            } else if (!read) {
                CircularProgressIndicator(Modifier.align(Alignment.Center))
            } else {
                Text(stringResource(R.string.cannot_show), Modifier.align(Alignment.Center), color = Color.White)
            }
            // A time lapse is for watching: a big play button over its last frame.
            val video = entry.video
            if (entry.timeLapse && video != null) {
                IconButton(
                    onClick = { openFile(context, video) },
                    modifier = Modifier.align(Alignment.Center).size(72.dp).clip(CircleShape).background(Color(0x99000000)),
                ) { Icon(AppIcons.Play, stringResource(R.string.play), Modifier.size(40.dp), tint = Color.White) }
            }

            AnimatedVisibility(controls, Modifier.align(Alignment.TopCenter), enter = fadeIn(), exit = fadeOut()) {
                Row(
                    Modifier.fillMaxWidth().background(Color(0x99000000)).statusBarsPadding().padding(4.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    IconButton(onClick = nav::back) { Icon(AppIcons.Back, stringResource(R.string.back), tint = Color.White) }
                    Column(Modifier.weight(1f)) {
                        Text(title(entry.mode, entry.make), style = MaterialTheme.typography.titleMedium, color = Color.White)
                        Text(dateTime(context, entry.finished), style = MaterialTheme.typography.bodySmall, color = Color(0xFFC5CBE0))
                    }
                    IconButton(onClick = delete) { Icon(AppIcons.Delete, stringResource(R.string.delete), tint = Color.White) }
                }
            }

            AnimatedVisibility(controls, Modifier.align(Alignment.BottomCenter), enter = fadeIn(), exit = fadeOut()) {
                Surface(
                    Modifier.fillMaxWidth(),
                    color = MaterialTheme.colorScheme.surfaceContainer.copy(alpha = 0.94f),
                    // See-through, so its text colour cannot be told from its colour.
                    contentColor = MaterialTheme.colorScheme.onSurface,
                    shape = RoundedCornerShape(topStart = 20.dp, topEnd = 20.dp),
                ) {
                    Column(Modifier.navigationBarsPadding().padding(20.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                        Text(summary(entry), style = MaterialTheme.typography.titleSmall)
                        if (entry.mode == NIGHT) NightControls(nav, entry)
                        entry.picture?.let {
                            Text(it.location, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        }
                        entry.video?.let {
                            Text(
                                if (entry.picture == null) it.location else stringResource(R.string.video_location, it.location),
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                        }
                        entry.videoNote?.let { Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.tertiary) }
                        if (entry.blurred.isNotEmpty()) {
                            Text(
                                stringResource(R.string.blurred_photos, entry.blurred.joinToString()),
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.tertiary,
                            )
                        }
                        if (entry.isTiff || entry.picture?.mime == "image/x-adobe-dng") {
                            Text(
                                stringResource(if (entry.isTiff) R.string.tiff_preview else R.string.hdr_dng_preview),
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                        }
                        if (entry.skipped.isNotEmpty()) {
                            val skipped = entry.skipped.size
                            Text(
                                pluralStringResource(if (details) R.plurals.photos_skipped else R.plurals.photos_skipped_show, skipped, skipped),
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.tertiary,
                                modifier = Modifier.clickable { details = !details },
                            )
                            if (details) {
                                entry.skipped.take(8).forEach {
                                    Text("${it.name}: ${it.reason}", style = MaterialTheme.typography.bodySmall)
                                }
                                if (skipped > 8) Text(pluralStringResource(R.plurals.and_more, skipped - 8, skipped - 8), style = MaterialTheme.typography.bodySmall)
                            }
                        }
                        Row(
                            Modifier.fillMaxWidth().padding(top = 8.dp),
                            horizontalArrangement = Arrangement.spacedBy(8.dp),
                        ) {
                            val picture = entry.picture
                            val video = entry.video
                            if (entry.timeLapse && video != null) {
                                Button(onClick = { openFile(context, video) }, modifier = Modifier.weight(1f)) {
                                    Icon(AppIcons.Play, null)
                                    Spacer(Modifier.width(8.dp))
                                    Text(stringResource(R.string.play))
                                }
                                FilledTonalButton(onClick = { shareFile(context, video) }, modifier = Modifier.weight(1f)) {
                                    Icon(AppIcons.Share, null)
                                    Spacer(Modifier.width(8.dp))
                                    Text(stringResource(R.string.share))
                                }
                            } else if (picture != null) {
                                Button(onClick = { openFile(context, picture) }, modifier = Modifier.weight(1f)) {
                                    Icon(AppIcons.Open, null)
                                    Spacer(Modifier.width(8.dp))
                                    Text(stringResource(R.string.open))
                                }
                                FilledTonalButton(onClick = { shareFile(context, picture) }, modifier = Modifier.weight(1f)) {
                                    Icon(AppIcons.Share, null)
                                    Spacer(Modifier.width(8.dp))
                                    Text(stringResource(R.string.share))
                                }
                                video?.let {
                                    FilledTonalButton(onClick = { openFile(context, it) }, modifier = Modifier.weight(1f)) {
                                        Icon(AppIcons.Play, null)
                                        Spacer(Modifier.width(8.dp))
                                        Text(stringResource(R.string.video))
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/** "Comet trails, fading over 30 photos · 24 photos, a 2.8 s video at 30 fps · made in 9 s". */
@Composable
private fun summary(entry: HistoryEntry): String {
    val title = title(entry.mode, entry.make)
    val what = if (entry.mode == "comet") stringResource(R.string.summary_fading, title, photos(entry.cometLength.roundToInt())) else title
    val frames = photos(entry.frames)
    val seconds = entry.videoSeconds?.takeIf { entry.video != null }
    val fps = entry.fps
    val made = when {
        seconds == null -> frames
        entry.timeLapse && fps != null -> stringResource(R.string.summary_time_lapse_fps, frames, seconds, fps)
        entry.timeLapse -> stringResource(R.string.summary_time_lapse, frames, seconds)
        fps != null -> stringResource(R.string.summary_video_fps, frames, seconds, fps)
        else -> stringResource(R.string.summary_video, frames, seconds)
    }
    return "$what · $made · " + stringResource(R.string.made_in, duration(entry.seconds))
}
