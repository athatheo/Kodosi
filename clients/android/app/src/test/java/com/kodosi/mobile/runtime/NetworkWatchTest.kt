package com.kodosi.mobile.runtime

import android.app.Application
import android.net.ConnectivityManager
import android.os.Looper
import java.util.concurrent.TimeUnit
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35])
class NetworkWatchTest {
    private val application: Application = RuntimeEnvironment.getApplication()
    private val connectivity = application.getSystemService(ConnectivityManager::class.java)
    private val main = shadowOf(Looper.getMainLooper())
    private var reports = 0
    private val watch = NetworkWatch(application) { reports++ }

    @Test
    fun aNetworkThatChangedWhileNothingWatchedIsReportedOnWaking() {
        watch.watch(true)
        main.idle()
        assertEquals(0, reports)
        watch.watch(false)
        shadowOf(connectivity).setDefaultNetworkActive(false)

        watch.watch(true)
        main.idle()

        assertEquals(1, reports)
    }

    @Test
    fun aChangeThatHadNotSettledBeforeSleepingIsReportedOnceOnWaking() {
        watch.watch(true)
        shadowOf(connectivity).networkCallbacks.single().onLost(checkNotNull(connectivity.activeNetwork))
        main.idle()
        watch.watch(false)

        watch.watch(true)
        main.idleFor(2, TimeUnit.SECONDS)

        assertEquals(1, reports)
    }
}
