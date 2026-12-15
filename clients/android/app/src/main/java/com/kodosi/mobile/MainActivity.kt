package com.kodosi.mobile

import android.content.ActivityNotFoundException
import android.content.Intent
import android.os.Bundle
import android.view.View
import android.view.WindowInsetsController
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.browser.auth.AuthTabIntent
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.MotionDurationScale
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.createLifecycleAwareWindowRecomposer
import androidx.compose.ui.unit.Density
import androidx.core.net.toUri
import androidx.core.view.doOnAttach
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.lifecycleScope
import com.kodosi.mobile.account.DeviceCode
import com.kodosi.mobile.account.SignInStage
import com.kodosi.mobile.people.PeopleStore
import com.kodosi.mobile.sessions.SessionNotifications
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.LocalEpaper
import com.kodosi.mobile.ui.ScreenRefresh
import com.kodosi.mobile.ui.appFamily
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch

private const val KODOSI_SCHEME = "kodosi"

private object StillMotion : MotionDurationScale {
    override val scaleFactor = 0f
}

class MainActivity : ComponentActivity() {
    private val model: AppModel get() = (application as KodosiApplication).model
    private val signIn = AuthTabIntent.registerActivityResultLauncher(this) { result ->
        if (result.resultCode == AuthTabIntent.RESULT_OK && result.resultUri?.scheme == SIGN_IN_SCHEME) {
            model.account.finishSignIn(result.resultUri.toString())
        } else if (model.account.state.value.stage == SignInStage.AwaitingBrowser) {
            if (result.resultCode == AuthTabIntent.RESULT_CANCELED) {
                model.account.cancelSignIn()
            } else {
                model.account.failSignIn(getString(R.string.sign_in_page_failed))
            }
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        model.start()
        if (savedInstanceState == null && (intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY) == 0) {
            receive(intent)
        }
        KodosiType.family = appFamily(model.preferences.state.value.appFont)
        val epaper = model.preferences.state.value.drawsForEpaper()
        model.video.paced = epaper
        val content: @Composable () -> Unit = {
            val preferences by model.preferences.state.collectAsStateWithLifecycle()
            LaunchedEffect(preferences.appFont) { KodosiType.family = appFamily(preferences.appFont) }
            val dark = when (preferences.appearance) {
                "dark" -> true
                "light" -> false
                else -> !epaper && isSystemInDarkTheme()
            }
            SideEffect(dark) {
                val light = WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS or
                    WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS
                window.decorView.doOnAttach { view ->
                    view.windowInsetsController?.setSystemBarsAppearance(if (dark) 0 else light, light)
                }
            }
            val system = LocalDensity.current
            val reader = epaper && EpaperMaker.device != null && LocalConfiguration.current.smallestScreenWidthDp >= 600
            val density = remember(system, reader, preferences.appTextIncrease) {
                val scale = if (reader) system.fontScale.coerceAtLeast(1f) else system.fontScale
                Density(
                    if (reader) system.density * 1.25f else system.density,
                    scale * (1f + preferences.appTextIncrease / 100f)
                )
            }
            CompositionLocalProvider(LocalEpaper provides epaper, LocalDensity provides density) {
                KodosiTheme(dark) {
                    if (epaper) {
                        ScreenRefresh { App(model, openSignIn = ::openSignIn) }
                    } else {
                        App(model, openSignIn = ::openSignIn)
                    }
                }
            }
        }
        if (epaper) {
            setContent(window.decorView.createLifecycleAwareWindowRecomposer(StillMotion, lifecycle), content)
        } else {
            setContent(content = content)
        }
        lifecycleScope.launch {
            model.preferences.state.first { it.drawsForEpaper() != epaper }
            recreate()
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        receive(intent)
    }

    override fun onDestroy() {
        if (isFinishing) model.closeDosiDraft()
        super.onDestroy()
    }

    override fun onResume() {
        super.onResume()
        privacy(background = false)
        lifecycleScope.launch { model.lock.unlock(this@MainActivity, automatic = true) }
        model.languageChanged()
        model.refresh()
        model.updatePush()
    }

    override fun onStart() {
        super.onStart()
        model.lock.foreground()
        model.lock.settle(this)
        model.present(true)
    }

    override fun onPause() {
        privacy(background = true)
        super.onPause()
    }

    override fun onStop() {
        if (!isChangingConfigurations) model.present(false)
        model.lock.background()
        super.onStop()
    }

    private fun privacy(background: Boolean) {
        val locked = model.preferences.state.value.lock
        setRecentsScreenshotEnabled(!locked)
        window.decorView.contentSensitivity = if (background && locked) {
            View.CONTENT_SENSITIVITY_SENSITIVE
        } else {
            View.CONTENT_SENSITIVITY_AUTO
        }
    }

    private fun receive(intent: Intent) {
        if (intent.action == Intent.ACTION_SEND || intent.action == Intent.ACTION_SEND_MULTIPLE) return
        val opened = intent.data?.takeIf { it.scheme == KODOSI_SCHEME }?.toString()
        opened?.let(PeopleStore::invite)?.let { invite ->
            model.friendInvite.value = invite
            intent.data = null
        }
        opened?.let(DeviceCode::join)?.let { code ->
            model.deviceJoin.value = code
            intent.data = null
        }
        val session = intent.getStringExtra(SessionNotifications.SESSION)
        val account = intent.getStringExtra(SessionNotifications.ACCOUNT)
        if (session != null && account != null) {
            model.sessionTarget.value = AppModel.SessionTarget(session, account)
            intent.removeExtra(SessionNotifications.SESSION)
            intent.removeExtra(SessionNotifications.ACCOUNT)
        }
    }

    private fun openSignIn(page: String) {
        model.account.openedSignInPage()
        try {
            AuthTabIntent.Builder().build().launch(signIn, page.toUri(), SIGN_IN_SCHEME)
        } catch (failure: ActivityNotFoundException) {
            model.account.failSignIn(getString(R.string.sign_in_page_failed))
        }
    }
}
