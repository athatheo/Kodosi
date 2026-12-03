package com.kodosi.mobile.canvas

import android.content.Context
import android.net.wifi.WifiManager

class StreamingWifi(context: Context) {
    private val lock = context.getSystemService(WifiManager::class.java)
        ?.createWifiLock(WifiManager.WIFI_MODE_FULL_LOW_LATENCY, "Kodosi video")
        ?.apply { setReferenceCounted(false) }

    fun keep(on: Boolean) {
        runCatching { if (on) lock?.acquire() else lock?.release() }
    }
}
