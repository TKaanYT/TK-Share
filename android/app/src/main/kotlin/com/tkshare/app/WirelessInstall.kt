package com.tkshare.app

import android.content.Context
import android.net.nsd.NsdManager
import android.net.nsd.NsdServiceInfo
import android.os.Handler
import java.net.InetAddress
import java.net.NetworkInterface

/**
 * Tells the connected PC on which ports this phone's own "Wireless debugging" waits, so the owner types only the code.
 * Android announces them on the network, but many routers do not carry that from Wi-Fi to cable.
 * Reads the announcement only: switching it on and showing the code stay with the owner.
 */
class WirelessInstall(context: Context, private val handler: Handler, private val report: (pair: Int, connect: Int) -> Unit) {
    private val nsd = context.getSystemService(NsdManager::class.java)
    private val ports = intArrayOf(0, 0)
    private val waiting = ArrayDeque<Pair<Int, NsdServiceInfo>>()
    private var resolving = false
    private var stopped = false
    private val watches = listOf("_adb-tls-pairing._tcp", "_adb-tls-connect._tcp").mapIndexed { i, type ->
        Watch(i).also { nsd.discoverServices(type, NsdManager.PROTOCOL_DNS_SD, it) }
    }

    fun stop() {
        stopped = true
        for (w in watches) runCatching { nsd.stopServiceDiscovery(w) }
    }

    private inner class Watch(val kind: Int) : NsdManager.DiscoveryListener {
        override fun onServiceFound(s: NsdServiceInfo) { handler.post { waiting += kind to s; next() } }
        override fun onServiceLost(s: NsdServiceInfo) { handler.post { waiting.removeAll { it.second.serviceName == s.serviceName && it.first == kind }; set(kind, 0) } }
        override fun onDiscoveryStarted(type: String) = Unit
        override fun onDiscoveryStopped(type: String) = Unit
        override fun onStartDiscoveryFailed(type: String, error: Int) = Unit
        override fun onStopDiscoveryFailed(type: String, error: Int) = Unit
    }

    /** Android looks up one address at a time. */
    private fun next() {
        if (stopped || resolving) return
        val (kind, service) = waiting.removeFirstOrNull() ?: return
        resolving = true
        fun done(port: Int?) = handler.post { resolving = false; port?.let { set(kind, it) }; next() }
        @Suppress("DEPRECATION")
        nsd.resolveService(service, object : NsdManager.ResolveListener {
            override fun onResolveFailed(s: NsdServiceInfo, error: Int) { done(null) }
            override fun onServiceResolved(s: NsdServiceInfo) { done(s.port.takeIf { isThisPhone(s.host) }) }
        })
    }

    private fun set(kind: Int, port: Int) {
        if (stopped || ports[kind] == port) return
        ports[kind] = port
        report(ports[0], ports[1])
    }

    /** Another phone in the house may announce the same service. */
    private fun isThisPhone(a: InetAddress?) = a != null && runCatching { NetworkInterface.getByInetAddress(a) != null }.getOrDefault(false)
}
