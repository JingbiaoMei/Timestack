package io.github.jingbiaomei.timestack

import androidx.compose.foundation.Canvas
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathOperation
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
 * A small drawing of what a kind of stack makes: [mode] lighten (trails), comet (trails that fade),
 * mean (an average: still stars over a smooth sky), latest (a plain time lapse: a frame of film),
 * both (trails on film: a stack and a time lapse), median (an empty square, with the ghosts of the
 * people who walked through), darken (a still dusk, with no lights on the road) or hdr (a low sun over
 * mountains, and a bright meadow below them).
 */
@Composable
internal fun KindIllustration(mode: String, modifier: Modifier = Modifier) {
    Canvas(modifier) {
        clipRect {
            when (mode) {
                "median" -> square()
                "darken" -> dusk()
                "hdr" -> valley()
                NIGHT -> {
                    drawRect(Brush.verticalGradient(listOf(Color(0xFF080B24), Color(0xFF393E78), Color(0xFFFFB170)), endY = size.height * 0.84f))
                    stars()
                    ground()
                    cabin()
                }
                else -> {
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
    }
}

/** A square in daylight, buildings and an arch behind it, and faint ghosts of people passing. */
private fun DrawScope.square() {
    val w = size.width
    val h = size.height
    val horizon = h * 0.74f
    val sky = Brush.verticalGradient(listOf(Color(0xFF5F8FCB), Color(0xFFA9C7E8), Color(0xFFEAD9BC)), endY = horizon)
    drawRect(sky)
    val stone = Color(0xFF3A4258)
    val window = Color(0xFF59627A)
    // Left block, a tower, the arch and a right block.
    val blocks = listOf(
        Triple(0.03f, 0.40f, 0.22f),
        Triple(0.25f, 0.16f, 0.12f),
        Triple(0.37f, 0.30f, 0.34f),
        Triple(0.71f, 0.44f, 0.26f),
    )
    for ((x, top, width) in blocks) {
        drawRect(stone, Offset(w * x, h * top), Size(w * width, horizon - h * top + 1))
        // Rows of windows.
        var y = h * top + h * 0.06f
        while (y < horizon - h * 0.10f) {
            var wx = w * x + w * 0.025f
            while (wx < w * (x + width) - w * 0.04f) {
                drawRect(window, Offset(wx, y), Size(w * 0.022f, h * 0.05f))
                wx += w * 0.05f
            }
            y += h * 0.10f
        }
    }
    val archX = w * 0.37f + w * 0.34f * 0.32f
    val archW = w * 0.34f * 0.36f
    val archTop = h * 0.46f
    // A round-topped way through, standing on the ground, with the sky beyond it.
    val arch = Path().apply {
        moveTo(archX, horizon + 1)
        lineTo(archX, archTop + archW / 2)
        arcTo(Rect(archX, archTop, archX + archW, archTop + archW), 180f, 180f, false)
        lineTo(archX + archW, horizon + 1)
        close()
    }
    drawPath(arch, sky)
    drawRect(Brush.verticalGradient(listOf(Color(0xFFC2B6A0), Color(0xFF8E8471)), startY = horizon, endY = h), Offset(0f, horizon), Size(w, h - horizon))
    // The people who walked through, nearly gone.
    for ((x, scale) in listOf(0.18f to 1.0f, 0.47f to 0.8f, 0.62f to 0.9f, 0.86f to 1.1f)) {
        person(Offset(w * x, h * (0.93f + scale * 0.03f)), h * 0.34f * scale, Color.White.copy(alpha = 0.22f))
    }
}

/** A figure standing with its feet at [feet], [height] tall. */
private fun DrawScope.person(feet: Offset, height: Float, colour: Color) {
    val head = height * 0.18f
    drawCircle(colour, head / 2, Offset(feet.x, feet.y - height + head / 2))
    val body = height - head * 1.1f
    drawRoundRect(colour, Offset(feet.x - height * 0.13f, feet.y - body), Size(height * 0.26f, body), CornerRadius(height * 0.12f))
}

/** A still dusk: a crescent moon, dark hills and a road with no lights on it. */
private fun DrawScope.dusk() {
    val w = size.width
    val h = size.height
    drawRect(Brush.verticalGradient(listOf(Color(0xFF0A1030), Color(0xFF2A2D5C), Color(0xFF6E4B6F), Color(0xFFC07A5C)), endY = h * 0.85f))
    val moon = Offset(w * 0.24f, h * 0.26f)
    val r = h * 0.11f
    // The full disc less a slightly smaller one beside it, so the sky shows through the cut.
    val crescent = Path.combine(
        PathOperation.Difference,
        Path().apply { addOval(Rect(moon, r)) },
        Path().apply { addOval(Rect(moon + Offset(r * 0.45f, -r * 0.2f), r * 0.92f)) },
    )
    drawPath(crescent, Color(0xFFF4EBCB))
    ground()
    val road = Path().apply {
        moveTo(w * 0.30f, h)
        cubicTo(w * 0.42f, h * 0.92f, w * 0.70f, h * 0.90f, w * 0.60f, h * 0.84f)
        cubicTo(w * 0.55f, h * 0.81f, w * 0.64f, h * 0.79f, w * 0.68f, h * 0.78f)
        lineTo(w * 0.69f, h * 0.78f)
        cubicTo(w * 0.67f, h * 0.80f, w * 0.60f, h * 0.82f, w * 0.66f, h * 0.85f)
        cubicTo(w * 0.80f, h * 0.91f, w * 0.62f, h * 0.95f, w * 0.52f, h)
        close()
    }
    drawPath(road, Color(0xFF262833))
}

/** A low sun with a clear edge over snowy mountains, and firs on a meadow as bright as by day. */
private fun DrawScope.valley() {
    val w = size.width
    val h = size.height
    drawRect(Brush.verticalGradient(listOf(Color(0xFF5B84C4), Color(0xFFA9B4D2), Color(0xFFF3CFA8)), endY = h * 0.66f))
    val sun = Offset(w * 0.26f, h * 0.24f)
    drawCircle(Brush.radialGradient(listOf(Color(0xCCFFF3D0), Color(0x00FFF3D0)), sun, h * 0.42f), h * 0.42f, sun)
    drawCircle(Color(0xFFFFFBEE), h * 0.075f, sun)
    fun range(peaks: List<Pair<Float, Float>>, foot: Float, light: Color, shade: Color, snow: Boolean) {
        for ((x, top) in peaks) {
            val half = w * 0.17f
            val peak = Offset(w * x, h * top)
            for ((side, colour) in listOf(-1f to light, 1f to shade)) {
                val slope = Path().apply {
                    moveTo(peak.x, peak.y)
                    lineTo(peak.x + side * half, h * foot)
                    lineTo(peak.x, h * foot)
                    close()
                }
                drawPath(slope, colour)
                if (snow) {
                    val cap = Path().apply {
                        val drop = (h * foot - peak.y) * 0.36f
                        moveTo(peak.x, peak.y)
                        lineTo(peak.x + side * half * 0.36f, peak.y + drop)
                        lineTo(peak.x + side * half * 0.20f, peak.y + drop * 0.78f)
                        lineTo(peak.x + side * half * 0.10f, peak.y + drop * 1.12f)
                        lineTo(peak.x, peak.y + drop * 0.85f)
                        close()
                    }
                    drawPath(cap, if (side < 0) Color(0xFFFDF6EC) else Color(0xFFCBD0E2))
                }
            }
        }
    }
    range(listOf(0.10f to 0.42f, 0.42f to 0.36f, 0.94f to 0.40f, 0.70f to 0.22f), 0.72f, Color(0xFF8890B4), Color(0xFF666E96), snow = true)
    range(listOf(0.00f to 0.60f, 0.26f to 0.56f, 0.54f to 0.60f, 0.82f to 0.55f, 1.02f to 0.60f), 0.76f, Color(0xFF5B6684), Color(0xFF465070), snow = false)
    drawRect(Brush.verticalGradient(listOf(Color(0xFF6C8B4A), Color(0xFF45652F)), startY = h * 0.72f, endY = h), Offset(0f, h * 0.72f), Size(w, h * 0.28f))
    val random = Random(5)
    repeat(26) {
        val y = 0.78f + random.nextFloat() * 0.20f
        val colour = listOf(Color(0xFFE8CE50), Color(0xFFE4543F), Color(0xFFF2F2F8))[random.nextInt(3)]
        drawCircle(colour, h * 0.02f * (y - 0.6f) * 2f, Offset(random.nextFloat() * w, y * h))
    }
    for ((x, foot, tall) in listOf(Triple(0.07f, 0.95f, 0.50f), Triple(0.18f, 0.88f, 0.30f), Triple(0.60f, 0.85f, 0.22f), Triple(0.90f, 0.96f, 0.46f), Triple(0.80f, 0.87f, 0.26f))) {
        for (k in 0..3) {
            val top = h * (foot - tall * (1f - 0.19f * k))
            val half = h * tall * (0.09f + 0.05f * k)
            for ((side, colour) in listOf(-1f to Color(0xFF2F6240), 1f to Color(0xFF234C33))) {
                val bough = Path().apply {
                    moveTo(w * x, top)
                    lineTo(w * x + side * half, top + h * tall * 0.42f)
                    lineTo(w * x, top + h * tall * 0.38f)
                    close()
                }
                drawPath(bough, colour)
            }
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
