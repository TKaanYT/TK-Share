package com.tkshare.app

import android.content.Context
import android.os.Build
import android.provider.Settings
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import com.tkshare.app.core.Crypto
import com.tkshare.app.core.Pairing
import java.math.BigInteger
import java.security.KeyPairGenerator
import java.security.KeyStore
import java.security.spec.ECGenParameterSpec
import java.util.Date
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec
import javax.net.ssl.KeyManager
import javax.net.ssl.KeyManagerFactory
import javax.security.auth.x500.X500Principal

/** Keys live in the Android Keystore and cannot be copied off this phone. */
object Identity {
    private const val ALIAS = "identity"
    private const val WRAP = "storage"
    private val ks: KeyStore by lazy { KeyStore.getInstance("AndroidKeyStore").apply { load(null) } }

    @Synchronized private fun ensure() {
        if (ks.containsAlias(ALIAS)) return
        KeyPairGenerator.getInstance(KeyProperties.KEY_ALGORITHM_EC, "AndroidKeyStore").run {
            initialize(
                KeyGenParameterSpec.Builder(ALIAS, KeyProperties.PURPOSE_SIGN)
                    .setAlgorithmParameterSpec(ECGenParameterSpec("secp256r1"))
                    // TLS hands the Keystore a ready-made hash, hence DIGEST_NONE.
                    .setDigests(KeyProperties.DIGEST_NONE, KeyProperties.DIGEST_SHA256)
                    .setCertificateSubject(X500Principal("CN=tk-share"))
                    .setCertificateSerialNumber(BigInteger.ONE)
                    .setCertificateNotBefore(Date(1577836800000L))
                    .setCertificateNotAfter(Date(2461449600000L))
                    .build()
            )
            generateKeyPair()
        }
    }

    fun keyManagers(): Array<KeyManager> {
        ensure()
        // Only the TLS key goes in: the storage key is not a key pair.
        return KeyManagerFactory.getInstance(KeyManagerFactory.getDefaultAlgorithm()).apply { init(ks, null) }.keyManagers
    }

    fun fingerprint(): ByteArray { ensure(); return Crypto.sha256(ks.getCertificate(ALIAS).publicKey.encoded) }

    private fun wrapKey(): SecretKey = ks.getKey(WRAP, null) as SecretKey? ?: KeyGenerator
        .getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore").run {
            init(
                KeyGenParameterSpec.Builder(WRAP, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
                    .setKeySize(256).setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                    .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE).build()
            )
            generateKey()
        }

    fun protect(text: String): String = Cipher.getInstance("AES/GCM/NoPadding").run {
        init(Cipher.ENCRYPT_MODE, wrapKey())
        Base64.encodeToString(iv + doFinal(text.toByteArray()), Base64.NO_WRAP)
    }

    fun reveal(sealed: String): String = Cipher.getInstance("AES/GCM/NoPadding").run {
        val b = Base64.decode(sealed, Base64.NO_WRAP)
        init(Cipher.DECRYPT_MODE, wrapKey(), GCMParameterSpec(128, b, 0, 12))
        String(doFinal(b, 12, b.size - 12))
    }
}

/** The one computer this phone trusts, plus a short log of when it connected. */
class Store(context: Context) {
    private val prefs = context.getSharedPreferences("store", Context.MODE_PRIVATE)

    var pairing: Pairing?
        get() = prefs.getString("pairing", null)?.let { s -> runCatching { Pairing.parse(Identity.reveal(s)) }.getOrNull() }
        set(v) = prefs.edit().run {
            if (v == null) remove("pairing") else putString("pairing", Identity.protect(v.encode()))
            remove("history").apply()
        }

    var allowControl: Boolean
        get() = prefs.getBoolean("control", true)
        set(v) = prefs.edit().putBoolean("control", v).apply()

    var shareSound: Boolean
        get() = prefs.getBoolean("sound", true)
        set(v) = prefs.edit().putBoolean("sound", v).apply()

    /** Newest first: "startMillis|address". */
    val history: List<Pair<Long, String>>
        get() = prefs.getString("history", "")!!.lines().filter { '|' in it }
            .map { it.substringBefore('|').toLong() to it.substringAfter('|') }

    fun logConnection(address: String) {
        val lines = listOf("${System.currentTimeMillis()}|$address") + history.map { "${it.first}|${it.second}" }
        prefs.edit().putString("history", lines.take(5).joinToString("\n")).apply()
    }
}

fun phoneName(context: Context): String =
    Settings.Global.getString(context.contentResolver, Settings.Global.DEVICE_NAME)?.ifBlank { null }
        ?: "${Build.MANUFACTURER} ${Build.MODEL}"
