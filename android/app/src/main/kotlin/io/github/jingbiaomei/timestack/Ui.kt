package io.github.jingbiaomei.timestack

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.graphics.Matrix
import android.graphics.Paint
import android.graphics.RectF
import android.text.format.DateUtils
import android.widget.Toast
import androidx.compose.foundation.Image
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.detectTransformGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Card
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.drawscope.drawIntoCanvas
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import kotlin.concurrent.thread
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.withContext

@Composable
internal fun Section(title: String, content: @Composable () -> Unit) {
    Card(modifier = Modifier.fillMaxWidth()) {
        Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Text(title, style = MaterialTheme.typography.titleMedium)
            content()
        }
    }
}

/** A top bar with a back (or close) button on the left. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun BackBar(
    title: String,
    onBack: () -> Unit,
    icon: ImageVector = AppIcons.Back,
    iconDescription: String = stringResource(R.string.back),
    actions: @Composable () -> Unit = {},
) {
    TopAppBar(
        title = { Text(title) },
        navigationIcon = { IconButton(onClick = onBack) { Icon(icon, iconDescription) } },
        actions = { actions() },
    )
}

internal fun dateTime(context: Context, millis: Long): String = DateUtils.formatDateTime(
    context,
    millis,
    DateUtils.FORMAT_SHOW_DATE or DateUtils.FORMAT_SHOW_TIME or DateUtils.FORMAT_ABBREV_MONTH,
)

internal fun openFile(context: Context, file: Saved) =
    pass(context, Intent(Intent.ACTION_VIEW).setDataAndType(file.uri, file.mime).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION))

internal fun shareFile(context: Context, file: Saved) {
    val send = Intent(Intent.ACTION_SEND).setType(file.mime).putExtra(Intent.EXTRA_STREAM, file.uri)
        .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
    pass(context, Intent.createChooser(send, context.getString(R.string.share)))
}

/** Passes a file of the list on to another app. */
private fun pass(context: Context, intent: Intent) {
    val problem = try {
        context.startActivity(intent)
        return
    } catch (_: ActivityNotFoundException) {
        R.string.no_app_opens
    } catch (_: SecurityException) {
        // Deleted from the gallery while its page was open here: Android has nothing to pass on.
        val app = context.applicationContext
        thread { History.prune(app) }
        R.string.file_gone
    }
    Toast.makeText(context, problem, Toast.LENGTH_LONG).show()
}

/** How long a picture lies still before the part on screen is read. */
private const val SETTLE_MS = 120L

/**
 * A picture that fills its space and can be zoomed with two fingers or a double tap, and moved
 * when zoomed. [onTap] is a single tap. [bitmap] may be a smaller copy of [full]: then, a moment
 * after it stops moving, the part on screen is read again at the size the screen shows it, so it is
 * as sharp as the picture is, and fine detail such as stars does not flicker away in a small view.
 */
@Composable
internal fun ZoomableImage(
    bitmap: ImageBitmap,
    description: String,
    modifier: Modifier = Modifier,
    onTap: () -> Unit = {},
    full: FullPicture? = null,
) {
    var scale by remember { mutableFloatStateOf(1f) }
    var offset by remember { mutableStateOf(Offset.Zero) }
    BoxWithConstraints(modifier.fillMaxSize().clipToBounds()) {
        val viewWidth = constraints.maxWidth.toFloat()
        val viewHeight = constraints.maxHeight.toFloat()
        val fit = min(viewWidth / bitmap.width, viewHeight / bitmap.height)
        val fullWidth = full?.width ?: bitmap.width
        val fullFit = if (full == null) fit else min(viewWidth / full.width, viewHeight / full.height)
        // Zoom until a pixel of the picture is two of the screen's, and at least 4 times.
        val maxScale = max(4f, 2f / fullFit)
        val center = Offset(viewWidth / 2, viewHeight / 2)
        fun clamp(o: Offset, s: Float): Offset {
            val maxX = max(0f, (bitmap.width * fit * s - viewWidth) / 2)
            val maxY = max(0f, (bitmap.height * fit * s - viewHeight) / 2)
            return Offset(o.x.coerceIn(-maxX, maxX), o.y.coerceIn(-maxY, maxY))
        }
        // Zooms to [s] keeping the point under [at] where it is.
        fun zoomTo(s: Float, at: Offset, pan: Offset = Offset.Zero) {
            val newScale = s.coerceIn(1f, maxScale)
            offset = clamp(at - center - (at - center - offset) * (newScale / scale) + pan, newScale)
            scale = newScale
        }
        // How many of the picture's pixels make one of [bitmap]'s, and how many should make one at this zoom.
        val copy = (fullWidth.toFloat() / bitmap.width).roundToInt()
        fun wanted(s: Float) = (1f / (fullFit * s)).toInt().coerceAtLeast(1).takeHighestOneBit()
        var part by remember(full) { mutableStateOf<FullPicture.Part?>(null) }
        // From the picture's pixels to this space, before the zoom.
        val toView = remember(full, viewWidth, viewHeight) {
            Matrix().apply {
                setScale(fullFit, fullFit)
                postTranslate((viewWidth - (full?.width ?: 0) * fullFit) / 2, (viewHeight - (full?.height ?: 0) * fullFit) / 2)
            }
        }
        val paint = remember { Paint(Paint.FILTER_BITMAP_FLAG) }
        if (full != null) {
            LaunchedEffect(full, copy, viewWidth, viewHeight) {
                snapshotFlow { scale to offset }.collectLatest { (s, o) ->
                    if (wanted(s) == copy) return@collectLatest
                    delay(SETTLE_MS)
                    val onScreen = RectF(0f, 0f, viewWidth, viewHeight)
                    Matrix(toView).apply {
                        postScale(s, s, center.x, center.y)
                        postTranslate(o.x, o.y)
                        invert(this)
                    }.mapRect(onScreen)
                    part = withContext(Dispatchers.IO) { full.read(onScreen, wanted(s)) }
                }
            }
        }
        Image(
            bitmap,
            description,
            contentScale = ContentScale.Fit,
            modifier = Modifier
                .fillMaxSize()
                .pointerInput(viewWidth, viewHeight, bitmap.width, bitmap.height, full) {
                    detectTapGestures(
                        onTap = { onTap() },
                        onDoubleTap = { at -> if (scale > 1.05f) zoomTo(1f, center) else zoomTo(3f, at) },
                    )
                }
                .pointerInput(viewWidth, viewHeight, bitmap.width, bitmap.height, full) {
                    detectTransformGestures { centroid, pan, zoom, _ -> zoomTo(scale * zoom, centroid, pan) }
                }
                .graphicsLayer {
                    scaleX = scale
                    scaleY = scale
                    translationX = offset.x
                    translationY = offset.y
                }
                .drawWithContent {
                    drawContent()
                    // A part finer than the copy is always better; a coarser one only while the copy is too fine.
                    part?.takeIf { it.sample < copy || wanted(scale) > copy }?.let {
                        val place = Matrix(it.place).apply { postConcat(toView) }
                        drawIntoCanvas { canvas -> canvas.nativeCanvas.drawBitmap(it.bitmap, place, paint) }
                    }
                },
        )
    }
}
