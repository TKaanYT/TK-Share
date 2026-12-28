package com.tkshare.app.core

import java.net.DatagramPacket
import java.net.DatagramSocket
import java.net.InetSocketAddress
import kotlin.concurrent.thread

/** Answers the paired PC's call and stays silent to everybody else. */
class DiscoveryResponder(secret: ByteArray, private val tcpPort: Int, port: Int = Protocol.DISCOVERY_PORT) {
    private val key = Crypto.hkdf(secret, ByteArray(0), "discovery")
    private val socket = DatagramSocket(null).apply {
        reuseAddress = true
        broadcast = true
        bind(InetSocketAddress(port))
    }

    fun start() = thread(name = "discovery", isDaemon = true) {
        val buf = ByteArray(128)
        while (!socket.isClosed) runCatching {
            val p = DatagramPacket(buf, buf.size)
            socket.receive(p)
            val answer = answer(buf.copyOf(p.length)) ?: return@runCatching
            socket.send(DatagramPacket(answer, answer.size, p.socketAddress))
        }
    }

    fun answer(probe: ByteArray): ByteArray? {
        if (probe.size != 52 || !probe.copyOf(4).contentEquals(PROBE)) return null
        val nonce = probe.copyOfRange(4, 20)
        if (!Crypto.equal(probe.copyOfRange(20, 52), Crypto.hmac(key, PROBE, nonce))) return null
        val port = byteArrayOf((tcpPort shr 8).toByte(), tcpPort.toByte())
        return REPLY + port + Crypto.hmac(key, REPLY, nonce, port)
    }

    fun stop() = socket.close()

    private companion object {
        val PROBE = "TYP1".toByteArray()
        val REPLY = "TYR1".toByteArray()
    }
}
