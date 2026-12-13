package com.kodosi.mobile.runtime

import android.content.Context
import android.net.ConnectivityManager
import android.net.Network
import android.os.Handler
import android.os.Looper

class NetworkWatch(context: Context, private val onChange: () -> Unit) {
    private val connectivity = context.getSystemService(ConnectivityManager::class.java)
    private val main = Handler(Looper.getMainLooper())
    private val settled = Runnable {
        unreported = false
        onChange()
    }
    private var current = connectivity.activeNetwork
    private var unreported = false
    private var watching = false
    private val callback = object : ConnectivityManager.NetworkCallback() {
        override fun onAvailable(network: Network) {
            main.post { use(network) }
        }

        override fun onLost(network: Network) {
            main.post { if (network == current) use(null) }
        }
    }

    fun watch(on: Boolean) {
        if (on == watching) return
        watching = on
        if (on) {
            // Nothing watched the network while this was off. A change from
            // then, or one that had not settled, follows the caller's reports.
            val active = connectivity.activeNetwork
            if (active != current) unreported = true
            current = active
            connectivity.registerDefaultNetworkCallback(callback)
            if (unreported) main.post(settled)
        } else {
            connectivity.unregisterNetworkCallback(callback)
            main.removeCallbacks(settled)
        }
    }

    private fun use(network: Network?) {
        if (!watching || network == current) return
        current = network
        unreported = true
        main.removeCallbacks(settled)
        main.postDelayed(settled, 1_000)
    }
}
