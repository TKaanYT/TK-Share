package com.tkshare.app.core

import java.nio.ByteBuffer
import java.security.MessageDigest
import java.util.Base64
import javax.crypto.Cipher
import javax.crypto.Mac
import javax.crypto.spec.GCMParameterSpec
import javax.crypto.spec.SecretKeySpec

object Crypto {
    private const val LABEL = "tk-share/1/"

    fun sha256(vararg parts: ByteArray): ByteArray =
        MessageDigest.getInstance("SHA-256").run { parts.forEach(::update); digest() }

    fun hmac(key: ByteArray, vararg parts: ByteArray): ByteArray =
        Mac.getInstance("HmacSHA256").run {
            init(SecretKeySpec(key, "HmacSHA256")); parts.forEach(::update); doFinal()
        }

    /** HKDF-SHA256 (RFC 5869) for one 32-byte output block. */
    fun hkdf(secret: ByteArray, salt: ByteArray, info: String): ByteArray {
        val prk = hmac(if (salt.isEmpty()) ByteArray(32) else salt, secret)
        return hmac(prk, (LABEL + info).toByteArray(), byteArrayOf(1))
    }

    /** Constant time. */
    fun equal(a: ByteArray, b: ByteArray) = MessageDigest.isEqual(a, b)

    /** Six digits both screens show, so a person can check that the two ends are the same pair. */
    fun verifyCode(pcFp: ByteArray, phoneFp: ByteArray): String {
        val h = sha256((LABEL + "code").toByteArray(), pcFp, phoneFp)
        val n = (ByteBuffer.wrap(h).int.toLong() and 0xffffffffL) % 1_000_000
        val s = n.toString().padStart(6, '0')
        return s.substring(0, 3) + " " + s.substring(3)
    }
}

/** AES-256-GCM with a counter nonce: a replayed, reordered or altered record fails to open. */
class RecordCipher(key: ByteArray) {
    private val key = SecretKeySpec(key, "AES")
    private val cipher = Cipher.getInstance("AES/GCM/NoPadding")
    private var counter = 0L

    private fun init(mode: Int) {
        val nonce = ByteBuffer.allocate(12).putInt(0).putLong(counter++).array()
        cipher.init(mode, key, GCMParameterSpec(128, nonce))
    }

    /** Length prefix + ciphertext + tag. */
    fun seal(type: Int, body: ByteArray): ByteArray {
        init(Cipher.ENCRYPT_MODE)
        val out = ByteArray(4 + 1 + body.size + 16)
        ByteBuffer.wrap(out).putInt(out.size - 4)
        val n = cipher.update(byteArrayOf(type.toByte()), 0, 1, out, 4)
        cipher.doFinal(body, 0, body.size, out, 4 + n)
        return out
    }

    fun open(sealed: ByteArray): Message {
        init(Cipher.DECRYPT_MODE)
        val plain = cipher.doFinal(sealed)
        return Message(plain[0].toInt(), plain.copyOfRange(1, plain.size))
    }
}

class Message(val type: Int, val body: ByteArray)

/** What the phone learns from the QR code. */
class Pairing(val secret: ByteArray, val pcFp: ByteArray, val pcName: String) {
    fun encode(): String {
        val b = Base64.getUrlEncoder().withoutPadding()
        return listOf("TY1", b.encodeToString(secret), b.encodeToString(pcFp), b.encodeToString(pcName.toByteArray()))
            .joinToString(".")
    }

    companion object {
        fun parse(text: String): Pairing? = runCatching {
            val p = text.trim().split(".")
            require(p.size == 4 && p[0] == "TY1")
            val d = Base64.getUrlDecoder()
            val name = String(d.decode(p[3])).filter { !it.isISOControl() }.take(40).ifBlank { "PC" }
            Pairing(d.decode(p[1]), d.decode(p[2]), name)
                .also { require(it.secret.size == 32 && it.pcFp.size == 32) }
        }.getOrNull()
    }
}
