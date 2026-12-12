package com.kodosi.mobile.canvas

import android.content.Context
import android.net.wifi.WifiManager
import android.util.Log

class StreamingWifi(context: Context) {
    private val lock = context.getSystemService(WifiManager::class.java)
        ?.createWifiLock(WifiManager.WIFI_MODE_FULL_LOW_LATENCY, "Kodosi video")
        ?.apply { setReferenceCounted(false) }

    fun keep(on: Boolean) {
        val wifi = lock ?: return
        if (wifi.isHeld == on) return
        try {
            if (on) wifi.acquire() else wifi.release()
        } catch (error: RuntimeException) {
            Log.w("Kodosi", "Could not change low latency Wi-Fi mode.", error)
        }
    }
}
