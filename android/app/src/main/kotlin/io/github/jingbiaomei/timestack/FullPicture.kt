package io.github.jingbiaomei.timestack

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.BitmapRegionDecoder
import android.graphics.Matrix
import android.graphics.Rect
import android.graphics.RectF
import android.net.Uri
import android.util.Log
import androidx.exifinterface.media.ExifInterface

/**
 * A JPEG in the gallery, read a part at a time. A picture of 61 megapixels is too big to draw whole,
 * but the part of it on screen can be shown with every pixel it has. [width] and [height] are the
 * picture's as it is looked at, upright. Not for the main thread.
 */
class FullPicture private constructor(
    private val decoder: BitmapRegionDecoder,
    /** From a place in the file to the same place in the upright picture. */
    private val upright: Matrix,
    val width: Int,
    val height: Int,
) : AutoCloseable {

    /** One part, with a pixel for every [sample] of the picture's; [place] takes its pixels to theirs. */
    class Part(val bitmap: Bitmap, val sample: Int, val place: Matrix)

    /** The part inside [area], reduced [sample] times (a power of two), or null if it cannot be read. */
    fun read(area: RectF, sample: Int): Part? {
        val inFile = RectF()
        Matrix().also(upright::invert).mapRect(inFile, area)
        val part = Rect().also(inFile::roundOut)
        if (!part.intersect(0, 0, decoder.width, decoder.height)) return null
        var by = sample
        while (part.width().toLong() / by * (part.height() / by) > MAX_PIXELS) by *= 2
        // From a whole number of samples, so that the parts sit exactly where they belong.
        part.left -= part.left % by
        part.top -= part.top % by
        val options = BitmapFactory.Options().apply {
            inSampleSize = by
            inPreferredConfig = Bitmap.Config.HARDWARE
        }
        val bitmap = runCatching { decoder.decodeRegion(part, options) }
            .onFailure { Log.i(StackJob.TAG, "Part of a picture not read: ${it.message}") }.getOrNull() ?: return null
        val place = Matrix().apply {
            setScale(by.toFloat(), by.toFloat())
            postTranslate(part.left.toFloat(), part.top.toFloat())
            postConcat(upright)
        }
        return Part(bitmap, by, place)
    }

    override fun close() = decoder.recycle()

    companion object {
        /** Android refuses to draw a bitmap of more than 100 MB; this is 96. */
        private const val MAX_PIXELS = 24L shl 20

        fun open(context: Context, uri: Uri): FullPicture? = runCatching {
            val resolver = context.contentResolver
            val orientation = resolver.openInputStream(uri)?.use {
                ExifInterface(it).getAttributeInt(ExifInterface.TAG_ORIENTATION, ExifInterface.ORIENTATION_NORMAL)
            } ?: return@runCatching null
            val decoder = resolver.openFileDescriptor(uri, "r")?.use { BitmapRegionDecoder.newInstance(it) }
                ?: return@runCatching null
            val turned = orientation >= ExifInterface.ORIENTATION_TRANSPOSE
            val (width, height) = decoder.width to decoder.height
            FullPicture(decoder, upright(orientation, width.toFloat(), height.toFloat()), if (turned) height else width, if (turned) width else height)
        }.onFailure { Log.i(StackJob.TAG, "Picture not opened: ${it.message}") }.getOrNull()

        /** What an EXIF orientation asks for: where each place of a [w] x [h] file goes. */
        private fun upright(orientation: Int, w: Float, h: Float) = Matrix().apply {
            val (x, y) = when (orientation) {
                ExifInterface.ORIENTATION_FLIP_HORIZONTAL -> floatArrayOf(-1f, 0f, w) to floatArrayOf(0f, 1f, 0f)
                ExifInterface.ORIENTATION_ROTATE_180 -> floatArrayOf(-1f, 0f, w) to floatArrayOf(0f, -1f, h)
                ExifInterface.ORIENTATION_FLIP_VERTICAL -> floatArrayOf(1f, 0f, 0f) to floatArrayOf(0f, -1f, h)
                ExifInterface.ORIENTATION_TRANSPOSE -> floatArrayOf(0f, 1f, 0f) to floatArrayOf(1f, 0f, 0f)
                ExifInterface.ORIENTATION_ROTATE_90 -> floatArrayOf(0f, -1f, h) to floatArrayOf(1f, 0f, 0f)
                ExifInterface.ORIENTATION_TRANSVERSE -> floatArrayOf(0f, -1f, h) to floatArrayOf(-1f, 0f, w)
                ExifInterface.ORIENTATION_ROTATE_270 -> floatArrayOf(0f, 1f, 0f) to floatArrayOf(-1f, 0f, w)
                else -> return@apply
            }
            setValues(x + y + floatArrayOf(0f, 0f, 1f))
        }
    }
}
