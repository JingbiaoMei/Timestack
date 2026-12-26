package io.github.jingbiaomei.timestack

import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.DrawScope

/** A lit window and two firs cut into the glow above the hill. */
internal fun DrawScope.cabin() {
    val w = size.width
    val h = size.height
    val dark = Color(0xFF020309)
    for ((x, top) in listOf(0.18f to 0.26f, 0.31f to 0.43f)) {
        drawRect(dark, Offset((x - 0.01f) * w, 0.62f * h), Size(0.02f * w, 0.2f * h))
        repeat(3) { row ->
            val y = top + row * (0.71f - top) / 4
            val half = (0.71f - top) * (0.12f + row * 0.04f)
            drawPath(Path().apply {
                moveTo(x * w, y * h)
                lineTo((x - half) * w, (y + (0.71f - top) / 2) * h)
                lineTo((x + half) * w, (y + (0.71f - top) / 2) * h)
                close()
            }, dark)
        }
    }
    drawPath(Path().apply {
        moveTo(0.55f * w, 0.67f * h)
        lineTo(0.69f * w, 0.50f * h)
        lineTo(0.83f * w, 0.67f * h)
        close()
    }, dark)
    drawRect(dark, Offset(0.58f * w, 0.66f * h), Size(0.22f * w, 0.18f * h))
    for (x in listOf(0.645f, 0.695f)) {
        drawRect(Color(0xFFFFD98A), Offset(x * w, 0.69f * h), Size(0.04f * w, 0.08f * h))
    }
}
