package com.tkshare.app

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import com.tkshare.app.core.Pairing

/** Debug build only: stands in for the camera on an emulator. */
class TestPairReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        Store(context).pairing = Pairing.parse(intent.getStringExtra("qr").orEmpty())
    }
}
