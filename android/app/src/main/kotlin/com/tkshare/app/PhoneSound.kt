package com.tkshare.app

import android.Manifest
import android.annotation.SuppressLint
import android.content.Context
import android.content.pm.PackageManager
import android.media.AudioAttributes
import android.media.AudioFormat
import android.media.AudioPlaybackCaptureConfiguration
import android.media.AudioRecord
import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaFormat
import android.media.projection.MediaProjection
import java.nio.ByteBuffer
import java.nio.ByteOrder
import kotlin.concurrent.thread

/**
 * What the phone plays, as AAC. Android leaves out calls and apps that forbid it, and never adds the microphone.
 * Silence is not sent; an empty [onSound] says where it begins.
 */
@SuppressLint("MissingPermission") // checked by the caller with allowed()
class PhoneSound(projection: MediaProjection, private val onConfig: (ByteArray) -> Unit, private val onSound: (ByteArray) -> Unit) {
    @Volatile private var running = true
    private val record = AudioRecord.Builder()
        .setAudioPlaybackCaptureConfig(AudioPlaybackCaptureConfiguration.Builder(projection)
            .addMatchingUsage(AudioAttributes.USAGE_MEDIA).addMatchingUsage(AudioAttributes.USAGE_GAME)
            .addMatchingUsage(AudioAttributes.USAGE_UNKNOWN).build())
        .setAudioFormat(AudioFormat.Builder().setEncoding(AudioFormat.ENCODING_PCM_16BIT).setSampleRate(RATE)
            .setChannelMask(AudioFormat.CHANNEL_IN_STEREO).build())
        .setBufferSizeInBytes(BLOCK * 8).build()
    private val codec = try {
        MediaCodec.createEncoderByType(MediaFormat.MIMETYPE_AUDIO_AAC).apply {
            configure(MediaFormat.createAudioFormat(MediaFormat.MIMETYPE_AUDIO_AAC, RATE, 2).apply {
                setInteger(MediaFormat.KEY_AAC_PROFILE, MediaCodecInfo.CodecProfileLevel.AACObjectLC)
                setInteger(MediaFormat.KEY_BIT_RATE, 160_000)
                setInteger(MediaFormat.KEY_MAX_INPUT_SIZE, BLOCK)
            }, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
        }
    } catch (e: Exception) { record.release(); throw e }

    init {
        thread(name = "sound", isDaemon = true, priority = Thread.MAX_PRIORITY) {
            // A phone that will not record or encode still shows its screen.
            runCatching { record.startRecording(); codec.start(); work() }
            runCatching { record.stop() }
            runCatching { codec.stop() }
            record.release()
            codec.release()
        }
    }

    private fun work() {
        val block = ByteBuffer.allocateDirect(BLOCK).order(ByteOrder.nativeOrder())
        val info = MediaCodec.BufferInfo()
        var fed = 0L
        var still = 0
        var silent = true
        while (running) {
            block.clear()
            val n = record.read(block, BLOCK)
            if (n < 0) return
            if (n == 0) continue
            still = if (block.quiet(n)) still + 1 else 0
            if (still > QUIET_BLOCKS) {
                if (!silent) { silent = true; onSound(ByteArray(0)) }
                continue
            }
            silent = false
            val i = codec.dequeueInputBuffer(20_000)
            if (i >= 0) {
                block.position(0).limit(n)
                codec.getInputBuffer(i)!!.apply { clear(); put(block) }
                codec.queueInputBuffer(i, 0, n, fed / 4 * 1_000_000 / RATE, 0)
                fed += n
            }
            while (true) {
                val o = codec.dequeueOutputBuffer(info, 0)
                if (o == MediaCodec.INFO_OUTPUT_FORMAT_CHANGED) continue
                if (o < 0) break
                val out = codec.getOutputBuffer(o)!!
                out.position(info.offset).limit(info.offset + info.size)
                val bytes = ByteArray(info.size).also { out.get(it) }
                if (info.flags and MediaCodec.BUFFER_FLAG_CODEC_CONFIG != 0) onConfig(bytes) else if (bytes.isNotEmpty()) onSound(bytes)
                codec.releaseOutputBuffer(o, false)
            }
        }
    }

    private fun ByteBuffer.quiet(n: Int): Boolean {
        for (i in 0 until n / 8) if (getLong(i * 8) != 0L) return false
        return true
    }

    fun stop() { running = false }

    companion object {
        private const val RATE = 48_000
        /** One AAC frame: 1024 samples, two channels, 16 bit. */
        private const val BLOCK = 1024 * 4
        private const val QUIET_BLOCKS = 25
        fun allowed(context: Context) = context.checkSelfPermission(Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED
    }
}
