package com.tkshare.app

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.media.AudioAttributes
import android.media.AudioFormat
import android.media.AudioTrack
import android.os.Handler
import android.os.Looper
import com.tkshare.app.core.Pairing
import kotlin.math.PI
import kotlin.math.sin

/** Debug build only: stands in for the camera on an emulator, and plays a quiet tone ("tone" = seconds). */
class TestPairReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val seconds = intent.getStringExtra("tone")?.toInt()
        if (seconds != null) {
            val rate = 48_000
            val wave = ShortArray(rate * 2) { (300 * sin(2 * PI * 440 * (it / 2) / rate)).toInt().toShort() }
            val track = AudioTrack.Builder().setTransferMode(AudioTrack.MODE_STATIC).setBufferSizeInBytes(wave.size * 2)
                .setAudioFormat(AudioFormat.Builder().setEncoding(AudioFormat.ENCODING_PCM_16BIT).setSampleRate(rate).setChannelMask(AudioFormat.CHANNEL_OUT_STEREO).build())
                .setAudioAttributes(AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_MEDIA).build()).build()
            track.write(wave, 0, wave.size)
            track.setLoopPoints(0, rate, -1)
            track.play()
            Handler(Looper.getMainLooper()).postDelayed({ track.release() }, seconds * 1000L)
            return
        }
        Store(context).pairing = Pairing.parse(intent.getStringExtra("qr").orEmpty())
    }
}
