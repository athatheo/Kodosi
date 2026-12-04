package com.kodosi.mobile.account

import android.app.Activity
import android.app.Application
import android.app.KeyguardManager
import com.kodosi.mobile.AppPreferences
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], application = Application::class)
class AppLockTest {
    @Test
    fun aLockThatCanNoLongerProveItselfTurnsOff() {
        val application = RuntimeEnvironment.getApplication()
        val preferences = AppPreferences(application)
        preferences.update { it.copy(lock = true) }
        val lock = AppLock(preferences)
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val keyguard = shadowOf(activity.getSystemService(KeyguardManager::class.java))

        keyguard.setIsDeviceSecure(true)
        lock.settle(activity)
        assertTrue(preferences.state.value.lock)
        assertTrue(lock.locked.value)

        keyguard.setIsDeviceSecure(false)
        lock.settle(activity)
        assertFalse(preferences.state.value.lock)
        assertFalse(lock.locked.value)
    }
}
