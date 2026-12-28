package com.tkshare.app

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.graphics.Point
import android.hardware.display.DisplayManager
import android.hardware.display.VirtualDisplay
import android.media.projection.MediaProjection
import android.media.projection.MediaProjectionManager
import android.net.ConnectivityManager
import android.net.wifi.WifiManager
import android.os.Handler
import android.os.HandlerThread
import android.os.IBinder
import android.os.PowerManager
import android.os.Process
import android.os.SystemClock
import android.view.Display
import com.tkshare.app.core.DiscoveryResponder
import com.tkshare.app.core.Message
import com.tkshare.app.core.Pairing
import com.tkshare.app.core.PhoneServer
import com.tkshare.app.core.Protocol
import com.tkshare.app.core.Session
import java.net.InetAddress
import java.nio.ByteBuffer

/** Owns the shared screen: runs only between "start" and "stop", always with a visible notification. */
class ShareService : Service(), PhoneServer.Listener {
    private val worker = HandlerThread("share", Process.THREAD_PRIORITY_DISPLAY).apply { start() }
    private val handler by lazy { Handler(worker.looper) }
    private lateinit var store: Store
    private lateinit var pairing: Pairing
    private var projection: MediaProjection? = null
    private var display: VirtualDisplay? = null
    private var encoder: ScreenEncoder? = null
    private var server: PhoneServer? = null
    private var discovery: DiscoveryResponder? = null
    private var session: Session? = null
    private var wireless: WirelessInstall? = null
    private var sound: PhoneSound? = null
    private var soundWanted = false
    private var lastCut = 0L
    private var size = Point()
    private var bitrate = MIN_BITRATE
    /** How many of the largest picture sizes this phone's encoder turned out not to manage. */
    private var tooBig = 0
    private var stopping = false

    private val displays by lazy { getSystemService(DisplayManager::class.java) }
    private val multicast by lazy { getSystemService(WifiManager::class.java).createMulticastLock("tk-share:discovery") }
    // Low latency counts only while this app is in front, which it rarely is while mirroring; high performance
    // keeps Wi-Fi from dozing behind other apps too. Without it packets wait up to a second.
    @Suppress("DEPRECATION")
    private val fastWifi by lazy { getSystemService(WifiManager::class.java).run {
        listOf(WifiManager.WIFI_MODE_FULL_HIGH_PERF, WifiManager.WIFI_MODE_FULL_LOW_LATENCY).map { createWifiLock(it, "tk-share:stream$it") }
    } }
    // The screen has to stay on while mirrored; no window of ours is in front to ask for that.
    @Suppress("DEPRECATION")
    private val awake by lazy { getSystemService(PowerManager::class.java).newWakeLock(PowerManager.SCREEN_DIM_WAKE_LOCK, "tk-share:screen") }

    private val rotation = object : DisplayManager.DisplayListener {
        override fun onDisplayAdded(id: Int) = Unit
        override fun onDisplayRemoved(id: Int) = Unit
        override fun onDisplayChanged(id: Int) {
            if (id == Display.DEFAULT_DISPLAY && session != null && screenSize(this@ShareService) != size) startEncoder()
        }
    }
    private val idle = Runnable { stop(getString(R.string.stopped_idle)) }
    private val improve = object : Runnable {
        override fun run() {
            bitrate = (bitrate * 1.15).toInt().coerceAtMost(topBitrate())
            encoder?.setBitrate(bitrate)
            handler.postDelayed(this, 5000)
        }
    }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent?.action == ACTION_STOP) { handler.post { stop(null) }; return START_NOT_STICKY }
        @Suppress("DEPRECATION")
        val consent = intent?.getParcelableExtra<Intent>(EXTRA_CONSENT)
        store = Store(this)
        val pc = store.pairing
        channels()
        if (consent == null || pc == null || projection != null) {
            if (projection == null) stopSelf()
            return START_NOT_STICKY
        }
        pairing = pc
        startForeground(NOTE_ONGOING, ongoing(null), ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PROJECTION)
        handler.post { runCatching { begin(consent) }.onFailure { stop(it.message ?: it.javaClass.simpleName) } }
        return START_NOT_STICKY
    }

    private fun begin(consent: Intent) {
        val p = getSystemService(MediaProjectionManager::class.java).getMediaProjection(android.app.Activity.RESULT_OK, consent)!!
        projection = p
        p.registerCallback(object : MediaProjection.Callback() {
            override fun onStop() = stop(getString(R.string.stopped_system))
        }, handler)
        size = screenSize(this)
        // Without a surface nothing is captured; one is attached only while the PC is connected.
        display = p.createVirtualDisplay("tk-share", size.x, size.y, resources.displayMetrics.densityDpi,
            DisplayManager.VIRTUAL_DISPLAY_FLAG_AUTO_MIRROR, null, null, handler)
        displays.registerDisplayListener(rotation, handler)
        runCatching { multicast.acquire() }

        val fp = Identity.fingerprint()
        val s = PhoneServer(Identity.keyManagers(), fp, phoneName(this), pairing, this)
        server = s
        s.start()
        discovery = DiscoveryResponder(pairing.secret, s.port).also { it.start() }
        AppState.edit { ShareState(sharing = true, address = localAddress(this)) }
        handler.postDelayed(idle, IDLE_MS)
    }

    // --- PhoneServer.Listener: called on network threads, handed to the worker ---

    override fun onConnected(session: Session) { handler.post {
        if (stopping) return@post
        this.session = session
        handler.removeCallbacks(idle)
        bitrate = topBitrate() * 6 / 10
        soundWanted = false
        session.onCongested = { lost -> handler.post { if (this.session === session) congested(lost) } }
        val address = session.address.hostAddress ?: "?"
        store.logConnection(address)
        AppState.edit { it.copy(connection = Connection(pairing.pcName, address, System.currentTimeMillis())) }
        notes().notify(NOTE_ONGOING, ongoing(address))
        notes().notify(NOTE_ALERT, Notification.Builder(this, CHANNEL_ALERT)
            .setSmallIcon(R.drawable.ic_notify).setContentTitle(getString(R.string.note_connected, pairing.pcName))
            .setContentText(address).setTimeoutAfter(5000).setContentIntent(openApp()).build())
        fastWifi.forEach { runCatching { it.acquire() } }
        awake.acquire(12 * 60 * 60 * 1000L)
        sendStatus()
        startEncoder()
        handler.removeCallbacks(improve); handler.postDelayed(improve, 5000)
    } }

    override fun onDisconnected(session: Session) { handler.post {
        if (this.session !== session) return@post
        this.session = null
        ControlService.release()
        watchWireless(false)
        stopSound()
        stopEncoder()
        handler.removeCallbacks(improve)
        freeWifi()
        if (awake.isHeld) awake.release()
        AppState.edit { it.copy(connection = null, address = localAddress(this)) }
        if (!stopping) { notes().notify(NOTE_ONGOING, ongoing(null)); handler.postDelayed(idle, IDLE_MS) }
    } }

    override fun onRejected(address: InetAddress) = AppState.edit { it.copy(rejected = it.rejected + 1) }

    override fun onMessage(session: Session, message: Message) {
        when (message.type) {
            Protocol.KEYFRAME -> handler.post { if (this.session === session) { session.restartVideo(); freshPicture() } }
            Protocol.SETUP -> handler.post { if (this.session === session) watchWireless(message.body.firstOrNull()?.toInt() == 1) }
            Protocol.SOUND -> handler.post { if (this.session === session) { soundWanted = message.body.firstOrNull()?.toInt() == 1; updateSound() } }
            Protocol.TOUCH, Protocol.TEXT, Protocol.KEY, Protocol.SCROLL ->
                if (store.allowControl) ControlService.perform(message)
        }
    }

    private fun watchWireless(on: Boolean) {
        wireless?.stop()
        wireless = if (!on) null else runCatching {
            WirelessInstall(this, handler) { pair, connect ->
                session?.send(Protocol.DOORS, ByteBuffer.allocate(4).putShort(pair.toShort()).putShort(connect.toShort()).array())
            }
        }.getOrNull()
    }

    private fun sendStatus() {
        val control = store.allowControl && AppState.controlService.value
        // The second byte tells the PC why there is no control, so it can say what to do.
        val why = if (!ControlService.AVAILABLE) 0 else if (!store.allowControl) 2 else 1
        session?.send(Protocol.STATUS, byteArrayOf(if (control) 1 else 0, why.toByte(), if (soundAllowed()) 1 else 0))
    }

    private fun congested(lost: Boolean) {
        val now = SystemClock.elapsedRealtime()
        if (lost || now - lastCut > 1000) {
            lastCut = now
            bitrate = (bitrate * 0.7).toInt().coerceAtLeast(MIN_BITRATE)
            encoder?.setBitrate(bitrate)
            handler.removeCallbacks(improve); handler.postDelayed(improve, 8000)
        }
        if (lost) freshPicture()
    }

    private fun freeWifi() = fastWifi.forEach { if (it.isHeld) it.release() }

    // --- sound ---

    private fun soundAllowed() = store.shareSound && PhoneSound.allowed(this)

    private fun updateSound() {
        val s = session
        val p = projection
        if (s == null || p == null || !soundWanted || !soundAllowed()) return stopSound()
        if (sound == null) sound = runCatching { PhoneSound(p, { s.send(Protocol.SOUND_CONFIG, it) }, s::sendSound) }.getOrNull()
    }

    private fun stopSound() { sound?.stop(); sound = null }

    /** Some encoders ignore or delay a request for a full picture; a new one always starts with it. */
    private fun freshPicture() {
        handler.removeCallbacks(askAgain)
        asked = 0
        askAgain.run()
    }
    private var asked = 0
    private val askAgain = object : Runnable {
        override fun run() {
            if (session?.waitForKey != true || encoder?.works != true) return
            if (asked++ == 4) { startEncoder(); return }
            encoder?.requestKeyFrame()
            handler.postDelayed(this, 350)
        }
    }

    /** What the screen's size needs; more would only fill up the Wi-Fi and add delay. */
    private fun topBitrate() = (size.x * size.y * 7).coerceIn(4_000_000, MAX_BITRATE)

    private fun startEncoder() {
        stopEncoder()
        val s = session ?: return
        size = screenSize(this)
        val sizes = videoSizes(size.x, size.y)
        while (tooBig < sizes.size) {
            val (w, h) = sizes[tooBig]
            if (runCatching { startEncoder(s, w, h) }.isSuccess) return
            stopEncoder()
            tooBig++
        }
        stop(getString(R.string.stopped_encoder))
    }

    private fun startEncoder(s: Session, w: Int, h: Int) {
        var e: ScreenEncoder? = null
        // Failing before the first picture means the size is too much for this phone.
        val failed = Runnable { if (session === s && encoder === e) { if (e?.works != true) tooBig++; startEncoder() } }
        e = ScreenEncoder(w, h, handler, bitrate,
            onConfig = { cw, ch, csd ->
                s.sendVideoConfig(ByteBuffer.allocate(4 + csd.size).putShort(cw.toShort()).putShort(ch.toShort()).put(csd).array())
            },
            onFrame = s::sendFrame,
            onFailed = { handler.post(failed) })
        encoder = e
        display?.resize(w, h, resources.displayMetrics.densityDpi)
        display?.surface = e.surface
        handler.postDelayed({ if (encoder === e && !e.works) failed.run() }, 3000)
    }

    private fun stopEncoder() {
        display?.surface = null
        encoder?.release()
        encoder = null
    }

    private fun stop(reason: String?) {
        if (stopping) return
        stopping = true
        handler.removeCallbacksAndMessages(null)
        discovery?.stop()
        server?.stop()
        ControlService.release()
        watchWireless(false)
        stopSound()
        stopEncoder()
        display?.release()
        projection?.stop()
        displays.unregisterDisplayListener(rotation)
        for (release in listOf({ if (multicast.isHeld) multicast.release() }, ::freeWifi,
            { if (awake.isHeld) awake.release() })) runCatching(release)
        AppState.edit { ShareState(error = reason) }
        stopForeground(STOP_FOREGROUND_REMOVE)
        stopSelf()
    }

    override fun onCreate() { super.onCreate(); instance = this }
    override fun onDestroy() {
        instance = null
        handler.post { stop(null); worker.quitSafely() }
        super.onDestroy()
    }

    // --- notifications ---

    private fun notes() = getSystemService(NotificationManager::class.java)
    private fun channels() = notes().createNotificationChannels(listOf(
        NotificationChannel(CHANNEL_ONGOING, getString(R.string.channel_ongoing), NotificationManager.IMPORTANCE_LOW),
        NotificationChannel(CHANNEL_ALERT, getString(R.string.channel_alert), NotificationManager.IMPORTANCE_HIGH),
    ))
    private fun openApp() = PendingIntent.getActivity(this, 0, Intent(this, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE)
    private fun ongoing(address: String?) = Notification.Builder(this, CHANNEL_ONGOING)
        .setSmallIcon(R.drawable.ic_notify)
        .setContentTitle(if (address != null) getString(R.string.note_connected, pairing.pcName) else getString(R.string.note_waiting, pairing.pcName))
        .setContentText(address ?: getString(R.string.note_waiting_detail))
        .setOngoing(true).setContentIntent(openApp())
        .addAction(Notification.Action.Builder(null, getString(R.string.stop),
            PendingIntent.getService(this, 1, Intent(this, ShareService::class.java).setAction(ACTION_STOP), PendingIntent.FLAG_IMMUTABLE)).build())
        .build()

    companion object {
        const val EXTRA_CONSENT = "consent"
        private const val ACTION_STOP = "stop"
        private const val CHANNEL_ONGOING = "ongoing"
        private const val CHANNEL_ALERT = "alert"
        private const val NOTE_ONGOING = 1
        private const val NOTE_ALERT = 2
        private const val IDLE_MS = 10 * 60 * 1000L
        private const val MIN_BITRATE = 1_500_000
        private const val MAX_BITRATE = 20_000_000
        @Volatile private var instance: ShareService? = null

        fun start(context: Context, consent: Intent) =
            context.startForegroundService(Intent(context, ShareService::class.java).putExtra(EXTRA_CONSENT, consent))
        fun stop() { instance?.run { handler.post { stop(null) } } }
        fun settingsChanged() { instance?.run { handler.post { sendStatus(); updateSound() } } }
    }
}

@Suppress("DEPRECATION")
fun screenSize(context: Context): Point = Point().also {
    context.getSystemService(DisplayManager::class.java).getDisplay(Display.DEFAULT_DISPLAY).getRealSize(it)
}

fun localAddress(context: Context): String? {
    val cm = context.getSystemService(ConnectivityManager::class.java)
    return cm.getLinkProperties(cm.activeNetwork ?: return null)?.linkAddresses
        ?.map { it.address }?.firstOrNull { it is java.net.Inet4Address && it.isSiteLocalAddress }?.hostAddress
}
