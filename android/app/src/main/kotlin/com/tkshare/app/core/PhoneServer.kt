package com.tkshare.app.core

import java.io.DataInputStream
import java.io.EOFException
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.ServerSocket
import java.net.Socket
import java.net.SocketException
import java.security.GeneralSecurityException
import java.security.SecureRandom
import java.security.cert.CertificateException
import java.security.cert.X509Certificate
import java.util.Timer
import javax.net.ssl.KeyManager
import javax.net.ssl.SSLContext
import javax.net.ssl.SSLEngine
import javax.net.ssl.SSLException
import javax.net.ssl.SSLSocket
import javax.net.ssl.X509ExtendedTrustManager
import kotlin.concurrent.schedule
import kotlin.concurrent.thread

/**
 * Accepts exactly one computer: the paired one.
 * Layer 1 is TLS 1.3 where both sides prove a pinned key; layer 2 is AES-256-GCM keyed from the
 * QR secret, which never crosses the network. A client that fails either is dropped before any
 * screen data exists for it.
 */
class PhoneServer(
    private val keyManagers: Array<KeyManager>,
    private val phoneFp: ByteArray,
    private val phoneName: String,
    private val pairing: Pairing,
    private val listener: Listener,
    port: Int = Protocol.PORT,
) {
    interface Listener {
        fun onConnected(session: Session)
        fun onMessage(session: Session, message: Message)
        fun onDisconnected(session: Session)
        fun onRejected(address: InetAddress)
    }

    private class Refused(message: String) : CertificateException(message)

    private val trust = object : X509ExtendedTrustManager() {
        fun check(chain: Array<out X509Certificate>?) {
            val key = chain?.firstOrNull()?.publicKey?.encoded ?: throw Refused("no certificate")
            if (!Crypto.equal(Crypto.sha256(key), pairing.pcFp)) throw Refused("unknown computer")
        }
        override fun checkClientTrusted(c: Array<out X509Certificate>?, a: String?) = check(c)
        override fun checkClientTrusted(c: Array<out X509Certificate>?, a: String?, s: Socket?) = check(c)
        override fun checkClientTrusted(c: Array<out X509Certificate>?, a: String?, e: SSLEngine?) = check(c)
        override fun checkServerTrusted(c: Array<out X509Certificate>?, a: String?) = throw Refused("server")
        override fun checkServerTrusted(c: Array<out X509Certificate>?, a: String?, s: Socket?) = throw Refused("server")
        override fun checkServerTrusted(c: Array<out X509Certificate>?, a: String?, e: SSLEngine?) = throw Refused("server")
        override fun getAcceptedIssuers(): Array<X509Certificate> = emptyArray()
    }
    private val ssl = SSLContext.getInstance("TLS").apply { init(keyManagers, arrayOf(trust), SecureRandom()) }
    private val server = ServerSocket().apply {
        reuseAddress = true
        bind(InetSocketAddress(port))
    }
    private val waiting = HashMap<InetAddress, Int>()
    private val timer = Timer("handshake-timeout", true)
    private val lock = Any()
    private var current: Session? = null
    @Volatile private var stopped = false

    val port: Int get() = server.localPort

    fun start() = thread(name = "accept", isDaemon = true) {
        while (!stopped) {
            val raw = runCatching { server.accept() }.getOrNull() ?: continue
            val local = raw.inetAddress.run { isSiteLocalAddress || isLinkLocalAddress || isLoopbackAddress }
            if (!local || !enter(raw.inetAddress)) { runCatching { raw.close() }; continue }
            thread(name = "handshake", isDaemon = true) {
                val session = try { handshake(raw) } finally { leave(raw.inetAddress) }
                session?.let(::run)
            }
        }
    }

    /** One noisy device on the network must not be able to use up every handshake slot. */
    private fun enter(from: InetAddress) = synchronized(waiting) {
        val mine = waiting[from] ?: 0
        (mine < MAX_PER_ADDRESS && waiting.values.sum() < MAX_WAITING).also { if (it) waiting[from] = mine + 1 }
    }

    private fun leave(from: InetAddress) = synchronized(waiting) {
        val left = (waiting[from] ?: 1) - 1
        if (left > 0) waiting[from] = left else waiting.remove(from)
    }

    private fun handshake(raw: Socket): Session? {
        val deadline = timer.schedule(HANDSHAKE_MS) { runCatching { raw.close() } }
        try {
            raw.tcpNoDelay = true
            raw.sendBufferSize = SEND_BUFFER
            val socket = ssl.socketFactory.createSocket(raw, raw.inetAddress.hostAddress, raw.port, true) as SSLSocket
            socket.useClientMode = false
            socket.needClientAuth = true
            socket.enabledProtocols = arrayOf("TLSv1.3")
            socket.startHandshake()
            // The trust manager already refused strangers; never rely on one check alone.
            trust.check(socket.session.peerCertificates.filterIsInstance<X509Certificate>().toTypedArray())

            val input = DataInputStream(socket.inputStream.buffered(16 * 1024))
            val pcNonce = ByteArray(32).also(input::readFully)
            val phoneNonce = ByteArray(32).also(SecureRandom()::nextBytes)
            socket.outputStream.run { write(phoneNonce); flush() }
            val salt = Crypto.sha256(pcNonce, phoneNonce, pairing.pcFp, phoneFp)
            val session = Session(
                socket, input,
                RecordCipher(Crypto.hkdf(pairing.secret, salt, "pc>phone")),
                RecordCipher(Crypto.hkdf(pairing.secret, salt, "phone>pc")),
                raw.inetAddress,
            )
            val hello = session.read()
            if (hello.type != Protocol.HELLO || hello.body.firstOrNull()?.toInt() != Protocol.VERSION) throw Refused("hello")
            socket.soTimeout = SILENCE_MS
            session.send(Protocol.HELLO, byteArrayOf(Protocol.VERSION.toByte()) + phoneName.take(40).toByteArray())
            return session
        } catch (e: Exception) {
            if (e.isRefusal()) listener.onRejected(raw.inetAddress)
            runCatching { raw.close() }
            return null
        } finally {
            deadline.cancel()
        }
    }

    /** Lost Wi-Fi is not an attack; a wrong key, wrong secret or non-TLS client is. */
    private fun Throwable.isRefusal(): Boolean {
        val causes = generateSequence(this) { it.cause }.toList()
        return causes.none { it is SocketException || it is EOFException } &&
            causes.any { it is GeneralSecurityException || it is SSLException }
    }

    private fun run(session: Session) {
        // Only the paired PC reaches this point, so a second connection is that PC coming back.
        synchronized(lock) {
            if (stopped) { session.close(); return }
            current?.let { it.close(); listener.onDisconnected(it) }
            current = session
            listener.onConnected(session)
        }
        try {
            while (true) {
                val m = session.read()
                if (m.type == Protocol.PING) session.send(Protocol.PONG, m.body) else listener.onMessage(session, m)
            }
        } catch (_: Exception) {
        } finally {
            session.close()
            synchronized(lock) {
                if (current === session) { current = null; listener.onDisconnected(session) }
            }
        }
    }

    fun disconnect() = synchronized(lock) { current }?.bye() ?: Unit

    fun stop() {
        stopped = true
        runCatching { server.close() }
        disconnect()
        timer.cancel()
    }

    private companion object {
        const val MAX_WAITING = 16
        const val MAX_PER_ADDRESS = 3
        const val HANDSHAKE_MS = 5000L
        const val SILENCE_MS = 6000
        const val SEND_BUFFER = 128 * 1024
    }
}

class Session(
    private val socket: SSLSocket,
    private val input: DataInputStream,
    private val opener: RecordCipher,
    private val sealer: RecordCipher,
    val address: InetAddress,
) {
    private class Waiting(val message: Message, val since: Long)
    private val lock = Object()
    /** Everything but video leaves first: sound, answers and state are small and must not wait behind pictures. */
    private val urgent = ArrayDeque<Message>()
    private val video = ArrayDeque<Waiting>()
    /** When the picture being written right now was handed over; 0 = none. */
    private var writing = 0L
    @Volatile private var closed = false
    /** Nothing can be shown until the next full picture. */
    @Volatile var waitForKey = true
        private set

    /** Wi-Fi is slower than the pictures. True: so far behind that pictures were dropped and a full one is needed. */
    @Volatile var onCongested: ((lost: Boolean) -> Unit)? = null

    init {
        thread(name = "send", isDaemon = true, priority = Thread.MAX_PRIORITY) {
            try {
                val out = socket.outputStream
                while (true) {
                    val m = next()
                    out.write(sealer.seal(m.type, m.body))
                    if (m.type == Protocol.BYE) break
                }
            } catch (_: Exception) {
            }
            close()
        }
    }

    private fun next(): Message = synchronized(lock) {
        writing = 0
        while (urgent.isEmpty() && video.isEmpty()) lock.wait()
        urgent.removeFirstOrNull() ?: video.removeFirst().let { writing = it.since; it.message }
    }

    fun read(): Message {
        val n = input.readInt()
        if (n < 17 || n > Protocol.MAX_FROM_PC) throw java.io.IOException("bad length")
        return opener.open(ByteArray(n).also(input::readFully))
    }

    fun send(type: Int, body: ByteArray = ByteArray(0)) = synchronized(lock) {
        if (!closed) { urgent.addLast(Message(type, body)); lock.notifyAll() }
    }

    /** Sound that could not leave in time is worthless; dropping it keeps the rest on time. */
    fun sendSound(body: ByteArray) = synchronized(lock) {
        if (urgent.count { it.type == Protocol.SOUND_FRAME } < MAX_SOUND) send(Protocol.SOUND_FRAME, body)
    }

    /** Stays in line with the pictures it describes. */
    fun sendVideoConfig(body: ByteArray) = synchronized(lock) {
        if (!closed) { video.addLast(Waiting(Message(Protocol.VIDEO_CONFIG, body), now())); lock.notifyAll() }
    }

    /**
     * Live video. A short Wi-Fi hiccup is waited out: the computer catches up faster than the pictures were made,
     * while dropping them would freeze the picture until the encoder delivers a full one.
     */
    fun sendFrame(key: Boolean, body: ByteArray) {
        var news: Boolean? = null
        synchronized(lock) {
            if (closed) return
            if (key) waitForKey = false
            if (waitForKey) return
            val oldest = if (writing != 0L) writing else video.firstOrNull()?.since
            val late = if (oldest == null) 0 else now() - oldest
            if (late > LATE_MS) news = false
            if (late > LOST_MS) {
                dropFrames()
                if (!key) { waitForKey = true; news = true }
            }
            if (!waitForKey) { video.addLast(Waiting(Message(Protocol.VIDEO_FRAME, body), now())); lock.notifyAll() }
        }
        news?.let { onCongested?.invoke(it) }
    }

    private fun now() = System.nanoTime() / 1_000_000
    private fun dropFrames() { video.removeAll { it.message.type == Protocol.VIDEO_FRAME } }

    /** The PC lost track: what follows is useless to it until a full picture. */
    fun restartVideo() = synchronized(lock) { waitForKey = true; dropFrames() }

    fun bye() = synchronized(lock) { dropFrames(); send(Protocol.BYE) }

    fun close() {
        // Closing TLS may block on a dead link, so never do it on the caller's thread.
        thread(isDaemon = true) { runCatching { socket.close() } }
        synchronized(lock) {
            closed = true
            video.clear()
            urgent.clear()
            urgent.addLast(Message(Protocol.BYE, ByteArray(0))) // wakes the sender so its thread ends
            lock.notifyAll()
        }
    }

    private companion object {
        const val LATE_MS = 150
        const val LOST_MS = 1200
        const val MAX_SOUND = 25 // half a second
    }
}
