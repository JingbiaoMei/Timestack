package io.github.jingbiaomei.nightstack

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Matrix
import android.net.Uri
import android.util.LruCache
import android.util.Size
import androidx.exifinterface.media.ExifInterface
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlin.math.max

/**
 * Small pictures of the photos chosen for a stack, loaded a few at a time as they come on screen and
 * kept while there is room.
 */
class Thumbnails(private val context: Context) {
    private val cache = object : LruCache<Uri, Bitmap>(48 shl 20) {
        override fun sizeOf(key: Uri, value: Bitmap) = value.allocationByteCount
    }
    private val io = Dispatchers.IO.limitedParallelism(4)

    fun cached(uri: Uri): Bitmap? = cache.get(uri)

    suspend fun load(uri: Uri): Bitmap? = cache.get(uri) ?: withContext(io) {
        cache.get(uri) ?: runCatching { decode(uri) }.getOrNull()?.also { cache.put(uri, it) }
    }

    fun clear() = cache.evictAll()

    /**
     * The system's thumbnail if the folder's app has one (fast, and kept by Android), else the one
     * in the photo's EXIF, else the photo itself decoded small.
     */
    private fun decode(uri: Uri): Bitmap? {
        val resolver = context.contentResolver
        runCatching { resolver.loadThumbnail(uri, Size(SIDE, SIDE), null) }.getOrNull()?.let { return it }
        val exif = resolver.openInputStream(uri)?.use { ExifInterface(it) }
        val orientation = exif?.getAttributeInt(ExifInterface.TAG_ORIENTATION, ExifInterface.ORIENTATION_NORMAL)
            ?: ExifInterface.ORIENTATION_NORMAL
        exif?.takeIf { it.hasThumbnail() }?.thumbnailBitmap?.let { return upright(it, orientation) }
        val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        resolver.openInputStream(uri)?.use { BitmapFactory.decodeStream(it, null, bounds) }
        var sample = 1
        while (max(bounds.outWidth, bounds.outHeight) / (sample * 2) >= SIDE) sample *= 2
        val bitmap = resolver.openInputStream(uri)?.use {
            BitmapFactory.decodeStream(it, null, BitmapFactory.Options().apply { inSampleSize = sample })
        } ?: return null
        return upright(bitmap, orientation)
    }

    private fun upright(bitmap: Bitmap, orientation: Int): Bitmap {
        val degrees = when (orientation) {
            ExifInterface.ORIENTATION_ROTATE_90 -> 90f
            ExifInterface.ORIENTATION_ROTATE_180 -> 180f
            ExifInterface.ORIENTATION_ROTATE_270 -> 270f
            else -> return bitmap
        }
        return Bitmap.createBitmap(bitmap, 0, 0, bitmap.width, bitmap.height, Matrix().apply { postRotate(degrees) }, true)
    }

    private companion object {
        const val SIDE = 320
    }
}
