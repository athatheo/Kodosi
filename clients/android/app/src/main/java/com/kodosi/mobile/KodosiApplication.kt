package com.kodosi.mobile

import android.app.Application
import android.content.ComponentCallbacks2
import android.content.res.Configuration
import androidx.compose.runtime.Composer
import androidx.compose.runtime.tooling.ComposeStackTraceMode
import com.kodosi.mobile.dosi.DosiTalkService
import com.kodosi.mobile.notifications.FirebaseConfiguration
import com.kodosi.mobile.sessions.SessionNotifications

class KodosiApplication : Application() {
    val preferences: AppPreferences by lazy { AppPreferences(this) }
    val notifications: SessionNotifications by lazy { SessionNotifications(this, preferences) }
    private val made = lazy { AppModel(this, preferences, notifications) }
    val model: AppModel by made

    override fun onCreate() {
        super.onCreate()
        Composer.setDiagnosticStackTraceMode(ComposeStackTraceMode.Auto)
        FirebaseConfiguration.initialize(this)
        notifications.ensureChannels()
        DosiTalkService.ensureChannel(this)
    }

    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        if (made.isInitialized()) model.languageChanged()
    }

    override fun onTrimMemory(level: Int) {
        super.onTrimMemory(level)
        if (!made.isInitialized()) return
        if (level >= ComponentCallbacks2.TRIM_MEMORY_UI_HIDDEN) model.canvas.releaseIdleHistory()
        if (level >= ComponentCallbacks2.TRIM_MEMORY_BACKGROUND) {
            model.video.trim()
            model.documents.trim()
            model.canvas.pictures.clear()
            model.releaseKeptTerminals()
        }
    }
}
