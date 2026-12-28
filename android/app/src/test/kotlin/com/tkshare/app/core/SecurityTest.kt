package com.tkshare.app.core

import java.io.File
import java.net.InetAddress
import java.security.KeyStore
import java.security.cert.X509Certificate
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.TimeUnit
import javax.crypto.AEADBadTagException
import javax.net.ssl.KeyManagerFactory
import org.junit.After
import org.junit.Assert.*
import org.junit.Before
import org.junit.Test

/** The real phone server against the real PC code (Rust), as friend and as attacker. */
class SecurityTest {
    /** Built with: cd pc && cargo build --example peer */
    private val peer = listOf(
        File("../../pc/target/debug/examples/peer.exe"), File(System.getProperty("user.home"), ".cache/tk-share/pc/debug/examples/peer.exe"),
    ).maxBy { it.lastModified() }
    private val dir = File.createTempFile("tkshare", "").apply { delete(); mkdirs() }
    private val log = CopyOnWriteArrayList<String>()
    private lateinit var server: PhoneServer
    private lateinit var discovery: DiscoveryResponder
    private lateinit var secret: String

    @Before fun setUp() {
        val p12 = File(dir, "k.p12")
        ProcessBuilder(
            File(System.getProperty("java.home"), "bin/keytool").path, "-genkeypair", "-keyalg", "EC", "-groupname", "secp256r1",
            "-alias", "a", "-dname", "CN=t", "-storetype", "PKCS12", "-storepass", "testtest", "-keystore", p12.path,
        ).inheritIO().start().waitFor()
        val ks = KeyStore.getInstance("PKCS12").apply { p12.inputStream().use { load(it, "testtest".toCharArray()) } }
        val kmf = KeyManagerFactory.getInstance(KeyManagerFactory.getDefaultAlgorithm()).apply { init(ks, "testtest".toCharArray()) }
        val phoneFp = Crypto.sha256((ks.getCertificate("a") as X509Certificate).publicKey.encoded)

        val pairing = Pairing.parse(peer("pair", dir.path).trim())!!
        assertEquals("Test PC ğüş", pairing.pcName)
        secret = File(dir, "phoneFp").run { writeBytes(phoneFp); path }
        server = PhoneServer(kmf.keyManagers, phoneFp, "Test Telefon ğüş", pairing, object : PhoneServer.Listener {
            override fun onConnected(session: Session) {
                log += "connected"
                session.sendFrame(false, "dropped: not a full picture".toByteArray())
                session.sendFrame(true, ByteArray(300_000) { (it % 251).toByte() })
            }
            override fun onMessage(session: Session, message: Message) { log += "message ${message.type} ${String(message.body)}" }
            override fun onDisconnected(session: Session) { log += "disconnected" }
            override fun onRejected(address: InetAddress) { log += "rejected" }
        }, 0)
        server.start()
        discovery = DiscoveryResponder(pairing.secret, server.port).also { it.start() }
    }

    @After fun tearDown() { server.stop(); discovery.stop(); dir.deleteRecursively() }

    private fun peer(vararg args: String): String {
        val p = ProcessBuilder(peer.path, *args).redirectErrorStream(true).start()
        assertTrue("peer timed out", p.waitFor(30, TimeUnit.SECONDS))
        return p.inputStream.bufferedReader().readText()
    }
    private fun play(scenario: String) = peer(scenario, dir.path, server.port.toString()).trim()
    private fun settle() = Thread.sleep(300)

    @Test fun `paired pc connects, gets video, sends input, both show the same code`() {
        val out = play("good")
        val code = Crypto.verifyCode(Pairing.parse(File(dir, "qr").readText())!!.pcFp, File(dir, "phoneFp").readBytes())
        assertEquals("ready Test Telefon ğüş $code | video 300000 ok | rtt ok", out)
        settle()
        assertEquals(listOf("connected", "message ${Protocol.TEXT} merhaba", "disconnected"), log.toList())
    }
    @Test fun `unknown pc is refused even if it stole the qr secret`() { assertEquals("end", play("stranger").take(3)); settle(); assertEquals(listOf("rejected"), log.toList()) }
    @Test fun `right key with wrong secret is refused`() { assertEquals("end", play("wrong-secret").take(3)); settle(); assertEquals(listOf("rejected"), log.toList()) }
    @Test fun `client without certificate is refused`() { assertEquals("no data", play("no-cert")); settle(); assertEquals(listOf("rejected"), log.toList()) }
    @Test fun `old tls is refused`() { assertEquals("no data", play("tls12")); settle(); assertFalse("connected" in log) }
    @Test fun `plain garbage is refused`() { assertEquals("no data", play("garbage")); settle(); assertEquals(listOf("rejected"), log.toList()) }
    @Test fun `stranger cannot disturb a running session`() {
        assertEquals("stranger end | first still alive", play("intruder")); settle()
        assertEquals(1, log.count { it == "connected" }); assertTrue("rejected" in log)
    }
    @Test fun `silent connections do not lock the owner out`() { assertEquals("ready", play("slowloris")) }
    @Test fun `bits changed on the wire end the session`() { assertEquals("end after ready", play("tamper")) }
    @Test fun `phone answers only the paired pc`() { assertEquals("paired found ${server.port} | stranger silence", play("discovery")) }

    @Test fun `replayed reordered or altered records do not open`() {
        val key = ByteArray(32) { 7 }
        fun body(r: ByteArray) = r.copyOfRange(4, r.size)
        val s = RecordCipher(key); val a = body(s.seal(1, byteArrayOf(1))); val b = body(s.seal(1, byteArrayOf(2)))
        RecordCipher(key).run { assertEquals(1, open(a).body[0].toInt()); assertThrows(AEADBadTagException::class.java) { open(a) } }
        RecordCipher(key).run { assertThrows(AEADBadTagException::class.java) { open(b) } }
        a[0] = (a[0] + 1).toByte()
        RecordCipher(key).run { assertThrows(AEADBadTagException::class.java) { open(a) } }
    }
    @Test fun `broken qr codes are refused`() {
        for (t in listOf("", "TY1", "TY1.a.b.c", "TY1.AAAA.AAAA.AAAA", "http://x.y/z.q", "TY2.${"A".repeat(43)}.${"A".repeat(43)}.QQ"))
            assertNull(t, Pairing.parse(t))
    }
}
