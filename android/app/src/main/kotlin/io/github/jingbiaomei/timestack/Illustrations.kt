package io.github.jingbiaomei.timestack

import androidx.compose.foundation.Canvas
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.clipRect
import kotlin.random.Random

/** Star colours, from hot blue to cool orange. */
private val starColours = listOf(
    Color(0xFFDDE6FF), Color(0xFFFFFFFF), Color(0xFFBFD0FF), Color(0xFFFFE2B8), Color(0xFFFFC58F), Color(0xFFFFFFFF),
)

/**
 * A small drawing of what a kind of stack makes, with stars: [mode] lighten (trails), comet (trails
 * that fade), mean (an average: still stars over a smooth sky), latest (a plain time lapse: a frame
 * of film) or both (trails on film: a stack and a time lapse).
 */
@Composable
internal fun KindIllustration(mode: String, modifier: Modifier = Modifier) {
    Canvas(modifier) {
        clipRect {
            drawRect(Brush.verticalGradient(listOf(Color(0xFF03050F), Color(0xFF0E1838), Color(0xFF1B2A55))))
            when (mode) {
                "lighten", "both" -> trails(fade = false)
                "comet" -> trails(fade = true)
                else -> stars()
            }
            ground()
            if (mode == "latest" || mode == "both") filmStrip()
        }
    }
}

/** The edges of a strip of film, with sprocket holes, along the top and bottom. */
private fun DrawScope.filmStrip() {
    val band = size.height * 0.12f
    val edge = Color(0xFF15171F)
    drawRect(edge, size = Size(size.width, band))
    drawRect(edge, topLeft = Offset(0f, size.height - band), size = Size(size.width, band))
    val hole = Size(band * 0.7f, band * 0.5f)
    val step = hole.width * 2f
    var x = step / 4
    while (x < size.width) {
        for (y in listOf((band - hole.height) / 2, size.height - band + (band - hole.height) / 2)) {
            drawRoundRect(Color(0xFF3A3F52), Offset(x, y), hole, CornerRadius(hole.height / 4))
        }
        x += step
    }
}

/** Arcs around a pole above the frame: the stars turning through the night. */
private fun DrawScope.trails(fade: Boolean) {
    val pole = Offset(size.width * 0.72f, -size.height * 0.15f)
    val random = Random(7)
    val reach = size.width * 1.25f
    repeat(if (fade) 30 else 46) {
        val radius = reach * (0.06f + random.nextFloat() * 0.94f)
        val start = 15f + random.nextFloat() * 160f
        val sweep = if (fade) 26f else 36f
        val colour = starColours[random.nextInt(starColours.size)]
        val alpha = 0.3f + random.nextFloat() * 0.7f
        val width = (0.5f + random.nextFloat() * random.nextFloat() * 1.6f) * density
        val topLeft = pole - Offset(radius, radius)
        val arcSize = Size(radius * 2, radius * 2)
        if (!fade) {
            drawArc(colour.copy(alpha = alpha), start, sweep, false, topLeft, arcSize, style = Stroke(width, cap = StrokeCap.Round))
        } else {
            // A tail that brightens towards the star at its head.
            val pieces = 10
            for (i in 0 until pieces) {
                val a = alpha * (i + 1) / pieces
                drawArc(
                    colour.copy(alpha = a * a / alpha), start + sweep * i / pieces, sweep / pieces + 0.5f, false, topLeft, arcSize,
                    style = Stroke(width, cap = StrokeCap.Butt),
                )
            }
            val head = Math.toRadians((start + sweep).toDouble())
            val at = pole + Offset((radius * Math.cos(head)).toFloat(), (radius * Math.sin(head)).toFloat())
            drawCircle(colour.copy(alpha = alpha), width * 1.4f, at)
        }
    }
}

/** Sharp stars and a soft band of the Milky Way: what an average of a short sequence looks like. */
private fun DrawScope.stars() {
    drawRect(
        Brush.linearGradient(
            0f to Color.Transparent,
            0.5f to Color(0x30C8D2FF),
            1f to Color.Transparent,
            start = Offset(size.width * 0.15f, 0f),
            end = Offset(size.width * 0.75f, size.height),
        ),
    )
    val random = Random(11)
    repeat(90) {
        val at = Offset(random.nextFloat() * size.width, random.nextFloat() * size.height * 0.85f)
        val bright = random.nextFloat()
        val colour = starColours[random.nextInt(starColours.size)]
        val radius = (0.4f + bright * bright * bright * 1.4f) * density
        if (bright > 0.94f) drawCircle(colour.copy(alpha = 0.12f), radius * 2.2f, at)
        drawCircle(colour.copy(alpha = 0.35f + bright * 0.65f), radius, at)
    }
}

/** Dark hills along the bottom. */
private fun DrawScope.ground() {
    val w = size.width
    val h = size.height
    val hills = Path().apply {
        moveTo(0f, h * 0.80f)
        cubicTo(w * 0.18f, h * 0.70f, w * 0.30f, h * 0.74f, w * 0.42f, h * 0.82f)
        cubicTo(w * 0.55f, h * 0.90f, w * 0.70f, h * 0.68f, w * 0.86f, h * 0.76f)
        cubicTo(w * 0.93f, h * 0.79f, w * 0.97f, h * 0.80f, w, h * 0.79f)
        lineTo(w, h)
        lineTo(0f, h)
        close()
    }
    drawPath(hills, Color(0xFF020309))
}
