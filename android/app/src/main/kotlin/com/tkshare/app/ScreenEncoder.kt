package com.tkshare.app

import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaFormat
import android.os.Bundle
import android.os.Handler
import android.view.Surface
import java.nio.ByteBuffer

/**
 * Picture sizes to try, best first: the screen's shape, sides in whole 16-pixel blocks, nothing above what Windows
 * decodes (2304). Tried rather than asked for: many encoders state only the lying-down limit (1920x1080) yet do upright too.
 */
fun videoSizes(w: Int, h: Int): List<Pair<Int, Int>> = listOf(2304, 1920, 1600, 1280, 960, 640).map { limit ->
    val scale = minOf(1.0, limit.toDouble() / maxOf(w, h))
    val short = (minOf(w, h) * scale).toInt() / 16 * 16
    val long = (minOf(short.toDouble() * maxOf(w, h) / minOf(w, h) + 8, maxOf(w, h) * scale)).toInt() / 16 * 16
    if (w < h) short to long else long to short
}.distinct()

/** Hardware H.264 tuned for delay, not file size. Lives for one connection and one screen size. */
class ScreenEncoder(
    val width: Int, val height: Int, handler: Handler,
    private var bitrate: Int,
    private val onConfig: (width: Int, height: Int, csd: ByteArray) -> Unit,
    private val onFrame: (key: Boolean, body: ByteArray) -> Unit,
    private val onFailed: () -> Unit,
) {
    private val codec = MediaCodec.createEncoderByType(MediaFormat.MIMETYPE_VIDEO_AVC)
    val surface: Surface
    /** Turns true with the first picture. */
    @Volatile var works = false
        private set
    @Volatile private var released = false

    init {
        codec.setCallback(object : MediaCodec.Callback() {
            override fun onInputBufferAvailable(c: MediaCodec, i: Int) = Unit
            override fun onOutputFormatChanged(c: MediaCodec, f: MediaFormat) = Unit
            override fun onError(c: MediaCodec, e: MediaCodec.CodecException) { if (!released) onFailed() }
            override fun onOutputBufferAvailable(c: MediaCodec, i: Int, info: MediaCodec.BufferInfo) {
                if (released) return
                val out = c.getOutputBuffer(i) ?: return
                out.position(info.offset).limit(info.offset + info.size)
                if (info.flags and MediaCodec.BUFFER_FLAG_CODEC_CONFIG != 0) {
                    onConfig(width, height, ByteArray(info.size).also { b -> out.get(b) })
                } else if (info.size > 0) {
                    works = true
                    val key = info.flags and MediaCodec.BUFFER_FLAG_KEY_FRAME != 0
                    val body = ByteBuffer.allocate(9 + info.size)
                        .put(if (key) 1 else 0).putLong(info.presentationTimeUs).put(out).array()
                    onFrame(key, body)
                }
                c.releaseOutputBuffer(i, false)
            }
        }, handler)
        try {
            codec.configure(format(width, height), null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
            surface = codec.createInputSurface()
            codec.start()
        } catch (e: Exception) { released = true; codec.release(); throw e }
    }

    private fun format(w: Int, h: Int) = MediaFormat.createVideoFormat(MediaFormat.MIMETYPE_VIDEO_AVC, w, h).apply {
        setInteger(MediaFormat.KEY_COLOR_FORMAT, MediaCodecInfo.CodecCapabilities.COLOR_FormatSurface)
        setInteger(MediaFormat.KEY_BIT_RATE, bitrate)
        setInteger(MediaFormat.KEY_FRAME_RATE, 60)
        setFloat(MediaFormat.KEY_MAX_FPS_TO_ENCODER, 60f)
        // Full pictures are big and only cause a hiccup on weak Wi-Fi; nothing is lost on the way, so they are sent on request.
        setInteger(MediaFormat.KEY_I_FRAME_INTERVAL, 3600)
        setInteger(MediaFormat.KEY_MAX_B_FRAMES, 0)
        setInteger(MediaFormat.KEY_LATENCY, 1)
        setInteger(MediaFormat.KEY_PRIORITY, 0)
        // A still screen sends nothing new; repeating the last frame lets quality settle.
        setLong(MediaFormat.KEY_REPEAT_PREVIOUS_FRAME_AFTER, 100_000)
    }

    fun requestKeyFrame() = parameter(MediaCodec.PARAMETER_KEY_REQUEST_SYNC_FRAME, 0)

    fun setBitrate(value: Int) {
        if (value == bitrate) return
        bitrate = value
        parameter(MediaCodec.PARAMETER_KEY_VIDEO_BITRATE, value)
    }

    private fun parameter(key: String, value: Int) {
        if (!released) runCatching { codec.setParameters(Bundle().apply { putInt(key, value) }) }
    }

    fun release() {
        released = true
        runCatching { codec.stop() }
        codec.release()
        surface.release()
    }
}
