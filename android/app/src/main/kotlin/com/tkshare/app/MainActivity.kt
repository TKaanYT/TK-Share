package com.tkshare.app

import android.Manifest
import android.content.Intent
import android.media.projection.MediaProjectionConfig
import android.media.projection.MediaProjectionManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.provider.Settings
import android.widget.Toast
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.journeyapps.barcodescanner.ScanContract
import com.journeyapps.barcodescanner.ScanOptions
import com.tkshare.app.core.Crypto
import com.tkshare.app.core.Pairing

class MainActivity : ComponentActivity() {
    private val store by lazy { Store(this) }
    private var pairing by mutableStateOf<Pairing?>(null)
    private var scanned by mutableStateOf<Pairing?>(null)
    private var badCode by mutableStateOf(false)
    private var allowControl by mutableStateOf(true)
    private var shareSound by mutableStateOf(true)
    private var history by mutableStateOf(emptyList<Pair<Long, String>>())

    private val scan = registerForActivityResult(ScanContract()) { r ->
        val text = r.contents ?: return@registerForActivityResult
        scanned = Pairing.parse(text)
        badCode = scanned == null
    }
    private val consent = registerForActivityResult(ActivityResultContracts.StartActivityForResult()) { r ->
        r.data?.let { if (r.resultCode == RESULT_OK) ShareService.start(this, it) }
    }
    private val permissions = registerForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) { r ->
        // A no is remembered, so starting does not ask every time; the switch asks again.
        if (r[Manifest.permission.RECORD_AUDIO] == false) store.shareSound = false
        refresh()
        askConsent()
    }
    private val soundPermission = registerForActivityResult(ActivityResultContracts.RequestPermission()) {
        // After two refusals Android no longer asks; only the settings page can change it.
        if (!it && !shouldShowRequestPermissionRationale(Manifest.permission.RECORD_AUDIO)) {
            Toast.makeText(this, R.string.sound_settings, Toast.LENGTH_LONG).show()
            openAppInfo()
        }
        setSound(it)
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        setContent {
            val share by AppState.share.collectAsStateWithLifecycle()
            val service by AppState.controlService.collectAsStateWithLifecycle()
            MainScreen(
                ScreenModel(pairing?.pcName, pairing?.let { Crypto.verifyCode(it.pcFp, Identity.fingerprint()) }, share,
                    allowControl, service, shareSound, history, scanned?.pcName, badCode),
                object : ScreenActions {
                    override fun scan() = startScan()
                    override fun acceptScan() { scanned?.let { store.pairing = it }; scanned = null; refresh(); startSharing() }
                    override fun rejectScan() { scanned = null; badCode = false }
                    override fun start() = startSharing()
                    override fun stop() = ShareService.stop()
                    override fun forget() { ShareService.stop(); store.pairing = null; refresh() }
                    override fun setControl(on: Boolean) { store.allowControl = on; allowControl = on; ShareService.settingsChanged() }
                    override fun setSound(on: Boolean) =
                        if (on && !PhoneSound.allowed(this@MainActivity)) soundPermission.launch(Manifest.permission.RECORD_AUDIO) else this@MainActivity.setSound(on)
                    override fun openControlSettings() = startActivity(Intent(Settings.ACTION_ACCESSIBILITY_SETTINGS))
                    override fun openAppInfo() = this@MainActivity.openAppInfo()
                },
            )
        }
    }

    override fun onResume() { super.onResume(); refresh() }

    private fun refresh() { pairing = store.pairing; allowControl = store.allowControl; shareSound = store.shareSound && PhoneSound.allowed(this); history = store.history }

    private fun startScan() = scan.launch(ScanOptions().setDesiredBarcodeFormats(ScanOptions.QR_CODE)
        .setPrompt(getString(R.string.scan_prompt)).setBeepEnabled(false).setOrientationLocked(false))

    private fun startSharing() {
        val ask = buildList {
            if (Build.VERSION.SDK_INT >= 33) add(Manifest.permission.POST_NOTIFICATIONS)
            if (store.shareSound && !PhoneSound.allowed(this@MainActivity)) add(Manifest.permission.RECORD_AUDIO)
        }
        if (ask.isEmpty()) askConsent() else permissions.launch(ask.toTypedArray())
    }

    private fun openAppInfo() =
        startActivity(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", packageName, null)))

    private fun setSound(on: Boolean) { store.shareSound = on; refresh(); ShareService.settingsChanged() }

    private fun askConsent() {
        val m = getSystemService(MediaProjectionManager::class.java)
        consent.launch(
            // Whole screen only: with a single app, mouse positions would not match the picture.
            if (Build.VERSION.SDK_INT >= 34) m.createScreenCaptureIntent(MediaProjectionConfig.createConfigForDefaultDisplay())
            else m.createScreenCaptureIntent()
        )
    }
}
