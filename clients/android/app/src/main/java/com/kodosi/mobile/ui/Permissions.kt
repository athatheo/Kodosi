package com.kodosi.mobile.ui

import android.Manifest
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.SystemClock
import android.provider.Settings
import androidx.activity.compose.LocalActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.annotation.StringRes
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.lifecycle.compose.LifecycleResumeEffect
import com.kodosi.mobile.AppPreferences
import com.kodosi.mobile.KodosiApplication
import com.kodosi.mobile.R

private const val SILENT_REJECT_MILLIS = 500L

internal fun appSettingsIntent(context: Context): Intent = Intent(
    Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
    Uri.fromParts("package", context.packageName, null)
)

internal fun notificationSettingsIntent(context: Context, channelId: String? = null): Intent = if (channelId != null) {
    Intent(Settings.ACTION_CHANNEL_NOTIFICATION_SETTINGS)
        .putExtra(Settings.EXTRA_APP_PACKAGE, context.packageName)
        .putExtra(Settings.EXTRA_CHANNEL_ID, channelId)
} else {
    Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS)
        .putExtra(Settings.EXTRA_APP_PACKAGE, context.packageName)
}

internal fun appPreferences(context: Context): AppPreferences =
    (context.applicationContext as? KodosiApplication)?.preferences ?: AppPreferences(context)

@Stable
internal class RuntimePermission(
    granted: Boolean,
    rationale: Boolean,
    blocked: Boolean,
    private val launch: (Boolean) -> Unit,
    private val settings: () -> Unit
) {
    var granted by mutableStateOf(granted)
        internal set
    var rationale by mutableStateOf(rationale)
        internal set
    var blocked by mutableStateOf(blocked)
        internal set

    val shouldExplain: Boolean
        get() = !granted && rationale

    val permanentlyDenied: Boolean
        get() = !granted && blocked && !rationale

    fun request(openSettingsOnSilentReject: Boolean = false) {
        launch(openSettingsOnSilentReject)
    }

    fun openSettings() {
        settings()
    }
}

@Composable
internal fun rememberRuntimePermission(
    permission: String,
    preferences: AppPreferences,
    settings: (Context) -> Intent = ::appSettingsIntent,
    onResult: (Boolean) -> Unit = {}
): RuntimePermission {
    val context = LocalContext.current
    val activity = LocalActivity.current
    val currentSettings by rememberUpdatedState(settings)
    val currentResult by rememberUpdatedState(onResult)
    var launchedAt by remember { mutableLongStateOf(0L) }
    var hadRationale by remember { mutableStateOf(false) }
    var openOnSilentReject by remember { mutableStateOf(false) }

    fun isGranted(): Boolean = context.checkSelfPermission(permission) == PackageManager.PERMISSION_GRANTED

    fun showsRationale(): Boolean = activity?.shouldShowRequestPermissionRationale(permission) == true

    lateinit var state: RuntimePermission

    val launcher = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { allowed ->
        val explains = !allowed && showsRationale()
        val silentReject = !allowed &&
            !hadRationale &&
            !explains &&
            SystemClock.elapsedRealtime() - launchedAt < SILENT_REJECT_MILLIS
        val fixed = !allowed && !explains && (hadRationale || silentReject)
        state.granted = allowed
        state.rationale = explains
        state.blocked = fixed
        preferences.setPermissionBlocked(permission, fixed)
        currentResult(allowed)
        val openSettings = openOnSilentReject && silentReject
        openOnSilentReject = false
        if (openSettings) {
            context.startActivity(currentSettings(context))
        }
    }

    state = remember(permission, preferences) {
        val allowed = isGranted()
        val explains = !allowed && showsRationale()
        if (allowed || explains) preferences.setPermissionBlocked(permission, false)
        RuntimePermission(
            granted = allowed,
            rationale = explains,
            blocked = !allowed && !explains && preferences.permissionBlocked(permission),
            launch = { openIfSilent ->
                if (isGranted()) {
                    state.granted = true
                    state.rationale = false
                    state.blocked = false
                    preferences.setPermissionBlocked(permission, false)
                    currentResult(true)
                } else {
                    hadRationale = showsRationale()
                    launchedAt = SystemClock.elapsedRealtime()
                    openOnSilentReject = openIfSilent
                    launcher.launch(permission)
                }
            },
            settings = { context.startActivity(currentSettings(context)) }
        )
    }

    LifecycleResumeEffect(permission, preferences) {
        val allowed = isGranted()
        val explains = !allowed && showsRationale()
        state.granted = allowed
        state.rationale = explains
        if (allowed || explains) {
            state.blocked = false
            preferences.setPermissionBlocked(permission, false)
        } else {
            state.blocked = preferences.permissionBlocked(permission)
        }
        onPauseOrDispose {}
    }

    return state
}

@Stable
internal class LocalNetworkGate(val permission: RuntimePermission?, private val gate: (() -> Unit) -> Unit) {
    fun run(action: () -> Unit) = gate(action)
}

@Composable
internal fun rememberLocalNetworkGate(
    preferences: AppPreferences,
    @StringRes title: Int,
    @StringRes reason: Int,
    rememberDecline: Boolean = true,
    onResult: (Boolean) -> Unit = {}
): LocalNetworkGate {
    val currentResult by rememberUpdatedState(onResult)
    var asking by remember { mutableStateOf(false) }
    var declined by remember { mutableStateOf(false) }
    var pending by remember { mutableStateOf<(() -> Unit)?>(null) }
    val permission = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.CINNAMON_BUN) {
        rememberRuntimePermission(Manifest.permission.ACCESS_LOCAL_NETWORK, preferences) { granted ->
            val action = pending
            pending = null
            if (action != null) {
                action()
            } else {
                currentResult(granted)
            }
        }
    } else {
        null
    }
    if (asking) {
        ConfirmDialog(
            stringResource(title),
            stringResource(reason),
            stringResource(R.string.local_network_continue),
            {
                asking = false
                if (rememberDecline) preferences.localNetworkAsked() else declined = true
                val action = pending
                pending = null
                action?.invoke()
            },
            {
                asking = false
                if (permission != null) {
                    preferences.localNetworkAsked()
                    permission.request()
                } else {
                    val action = pending
                    pending = null
                    action?.invoke()
                }
            }
        )
    }
    return LocalNetworkGate(permission) { action ->
        if (permission != null &&
            !permission.granted &&
            !permission.permanentlyDenied &&
            !preferences.localNetworkAsked &&
            !declined
        ) {
            pending = action
            asking = true
        } else {
            action()
        }
    }
}
