package io.github.jingbiaomei.nightstack

import android.media.Image
import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaCodecInfo.CodecCapabilities
import android.media.MediaCodecInfo.CodecProfileLevel
import android.media.MediaCodecList
import android.media.MediaFormat
import android.media.MediaMuxer
import android.os.SystemClock
import java.io.Closeable
import java.io.FileDescriptor

/**
 * Encodes frames into an H.264 MP4 with the phone's hardware video encoder. The caller writes each
 * frame straight into the encoder's input image; each frame lasts 1/[fps] s.
 */
class VideoWriter private constructor(
    private val codec: MediaCodec,
    private val muxer: MediaMuxer,
    val width: Int,
    val height: Int,
    private val fps: Int,
) : Closeable {
    private val info = MediaCodec.BufferInfo()
    private var track = -1
    private var muxing = false

    var frames = 0L
        private set

    private fun timeUs(frame: Long) = frame * 1_000_000L / fps

    /** Adds a frame: [fill] writes it into the encoder's YUV 4:2:0 input image. */
    fun frame(fill: (Image) -> Unit) {
        val index = inputBuffer()
        // A size of 0 would mean an empty frame, so give the buffer's capacity (or a frame's size).
        val size = codec.getInputBuffer(index)?.capacity()?.takeIf { it > 0 } ?: (width * height * 3 / 2)
        val image = codec.getInputImage(index) ?: error("The video encoder gave no image to fill.")
        fill(image)
        codec.queueInputBuffer(index, 0, size, timeUs(frames), 0)
        frames++
        drain(endOfStream = false)
    }

    /** Ends the video and completes the MP4. */
    fun finish() {
        codec.queueInputBuffer(inputBuffer(), 0, 0, timeUs(frames), MediaCodec.BUFFER_FLAG_END_OF_STREAM)
        drain(endOfStream = true)
        check(muxing) { "The video encoder gave no frames." }
        muxer.stop()
        muxing = false
    }

    override fun close() {
        quietly { codec.stop() }
        quietly { codec.release() }
        quietly { muxer.release() }
    }

    /** The next free input buffer, taking encoded frames out while waiting for one. */
    private fun inputBuffer(): Int {
        val deadline = SystemClock.elapsedRealtime() + TIMEOUT_MS
        while (true) {
            val index = codec.dequeueInputBuffer(10_000)
            if (index >= 0) return index
            drain(endOfStream = false)
            if (SystemClock.elapsedRealtime() > deadline) error("The video encoder stopped taking frames.")
        }
    }

    /** Moves encoded frames into the MP4: those ready now, or all up to the end of the stream. */
    private fun drain(endOfStream: Boolean) {
        val deadline = SystemClock.elapsedRealtime() + TIMEOUT_MS
        while (true) {
            val index = codec.dequeueOutputBuffer(info, if (endOfStream) 10_000L else 0L)
            when {
                index == MediaCodec.INFO_TRY_AGAIN_LATER -> {
                    if (!endOfStream) return
                    if (SystemClock.elapsedRealtime() > deadline) error("The video encoder did not finish.")
                }
                index == MediaCodec.INFO_OUTPUT_FORMAT_CHANGED -> {
                    check(!muxing) { "The video format changed part way." }
                    track = muxer.addTrack(codec.outputFormat)
                    muxer.start()
                    muxing = true
                }
                index >= 0 -> {
                    val buffer = codec.getOutputBuffer(index) ?: error("The video encoder lost a frame.")
                    if (info.flags and MediaCodec.BUFFER_FLAG_CODEC_CONFIG != 0) info.size = 0
                    if (info.size > 0) {
                        check(muxing) { "The video encoder gave a frame before its format." }
                        buffer.position(info.offset)
                        buffer.limit(info.offset + info.size)
                        muxer.writeSampleData(track, buffer, info)
                    }
                    codec.releaseOutputBuffer(index, false)
                    if (info.flags and MediaCodec.BUFFER_FLAG_END_OF_STREAM != 0) return
                }
            }
        }
    }

    companion object {
        private const val MIME = MediaFormat.MIMETYPE_VIDEO_AVC
        private const val TIMEOUT_MS = 10_000L

        /** Bits per pixel per frame: about 50 Mbit/s for 4K at 30 fps, like a phone's own 4K video. */
        private const val BITS_PER_PIXEL = 0.2

        /** An encoder that takes [width] x [height] at [fps] in flexible YUV 4:2:0; hardware first. */
        private fun encoderFor(width: Int, height: Int, fps: Int): MediaCodecInfo? =
            MediaCodecList(MediaCodecList.REGULAR_CODECS).codecInfos
                .filter { info -> info.isEncoder && info.supportedTypes.any { it.equals(MIME, ignoreCase = true) } }
                .sortedBy { !it.isHardwareAccelerated }
                .firstOrNull { info ->
                    val caps = info.getCapabilitiesForType(MIME)
                    CodecCapabilities.COLOR_FormatYUV420Flexible in caps.colorFormats &&
                        caps.videoCapabilities?.areSizeAndRateSupported(width, height, fps.toDouble()) == true
                }

        fun supports(width: Int, height: Int, fps: Int) = encoderFor(width, height, fps) != null

        /**
         * A writer for a [width] x [height] video at [fps], into the MP4 behind [fd] (open for reading and
         * writing). [rotation] (0, 90, 180 or 270) tells players to turn the picture.
         */
        fun create(fd: FileDescriptor, width: Int, height: Int, fps: Int, rotation: Int): VideoWriter {
            val info = encoderFor(width, height, fps) ?: error("This phone cannot encode a ${width}x$height video at $fps fps.")
            val caps = info.getCapabilitiesForType(MIME)
            val bitrate = caps.videoCapabilities?.bitrateRange?.clamp((width.toDouble() * height * fps * BITS_PER_PIXEL).toInt())
                ?: error("This phone's video encoder gave no bitrates.")
            fun format(high: Boolean) = MediaFormat.createVideoFormat(MIME, width, height).apply {
                setInteger(MediaFormat.KEY_COLOR_FORMAT, CodecCapabilities.COLOR_FormatYUV420Flexible)
                setInteger(MediaFormat.KEY_BIT_RATE, bitrate)
                setInteger(MediaFormat.KEY_FRAME_RATE, fps)
                setInteger(MediaFormat.KEY_I_FRAME_INTERVAL, 1)
                setInteger(MediaFormat.KEY_COLOR_STANDARD, MediaFormat.COLOR_STANDARD_BT709)
                setInteger(MediaFormat.KEY_COLOR_RANGE, MediaFormat.COLOR_RANGE_LIMITED)
                setInteger(MediaFormat.KEY_COLOR_TRANSFER, MediaFormat.COLOR_TRANSFER_SDR_VIDEO)
                if (high) {
                    // High profile looks better at the same size than the Baseline some encoders default to.
                    caps.profileLevels.filter { it.profile == CodecProfileLevel.AVCProfileHigh }.maxByOrNull { it.level }?.let {
                        setInteger(MediaFormat.KEY_PROFILE, it.profile)
                        setInteger(MediaFormat.KEY_LEVEL, it.level)
                    }
                }
            }
            val codec = MediaCodec.createByCodecName(info.name)
            try {
                try {
                    codec.configure(format(high = true), null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
                } catch (_: Exception) {
                    codec.reset()
                    codec.configure(format(high = false), null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
                }
                val muxer = MediaMuxer(fd, MediaMuxer.OutputFormat.MUXER_OUTPUT_MPEG_4)
                try {
                    muxer.setOrientationHint(rotation)
                    codec.start()
                } catch (e: Exception) {
                    muxer.release()
                    throw e
                }
                return VideoWriter(codec, muxer, width, height, fps)
            } catch (e: Exception) {
                codec.release()
                throw e
            }
        }
    }
}
