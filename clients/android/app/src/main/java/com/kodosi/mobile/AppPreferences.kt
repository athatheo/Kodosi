package com.kodosi.mobile

import android.content.Context
import androidx.core.content.edit
import com.kodosi.mobile.canvas.BrowserPage
import com.kodosi.mobile.canvas.Canvas
import com.kodosi.mobile.runtime.RuntimeJson
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow

data class Preferences(
    val appearance: String = "system",
    val appFont: String = "system",
    val appTextIncrease: Int = 0,
    val epaper: String = "automatic",
    val booxFastPen: Boolean = false,
    val textSize: Int = 0,
    val keepScreenOn: Boolean = false,
    val lock: Boolean = false,
    val disabledViewers: Set<String> = emptySet(),
    val documentPages: Boolean = true,
    val documentDark: Boolean = true,
    val closedCanvas: Set<String> = emptySet(),
    val notifications: Boolean = true,
    val summaryFirst: Boolean = false,
    val barLayout: String = BarLayout().saved
) {
    fun closedCanvasParts(session: String, canvas: Canvas?): Set<String> =
        canvas?.partChanges().orEmpty().filter { (part, changed) -> "$session/$part/$changed" in closedCanvas }.keys
}

class AppPreferences(context: Context) {
    private val saved = context.getSharedPreferences(FILE, Context.MODE_PRIVATE)
    val state: StateFlow<Preferences>
        field = MutableStateFlow(
            Preferences(
                saved.getString("appearance", "system").orEmpty(),
                saved.getString("appFont", "system").orEmpty(),
                saved.getInt("appTextIncrease", 0).coerceIn(0, 40),
                saved.getString("epaper", "automatic").orEmpty(),
                saved.getBoolean("booxFastPen", false),
                saved.getInt("textSize", 0),
                saved.getBoolean("keepScreenOn", false),
                saved.getBoolean("lock", false),
                saved.getStringSet("disabledViewers", emptySet()).orEmpty().toSet(),
                saved.getBoolean("documentPages", true),
                saved.getBoolean("documentDark", true),
                saved.getStringSet("canvas/closed", emptySet()).orEmpty().toSet(),
                saved.getBoolean("notifications", true),
                saved.getBoolean("summaryFirst", false),
                saved.getString("barLayout", null) ?: BarLayout().saved
            )
        )
    val browserHistory: StateFlow<List<BrowserPage>>
        field = MutableStateFlow(
            runCatching {
                RuntimeJson.decodeFromString<List<BrowserPage>>(saved.getString("browser/history", "[]").orEmpty())
            }
                .getOrDefault(emptyList()).take(100)
        )
    val notificationPermissionAsked: Boolean get() = saved.getBoolean("notifications/asked", false)

    fun notificationPermissionAsked() {
        saved.edit { putBoolean("notifications/asked", true) }
    }

    val localNetworkAsked: Boolean get() = saved.getBoolean("localNetwork/asked", false)

    fun localNetworkAsked() {
        saved.edit { putBoolean("localNetwork/asked", true) }
    }

    fun permissionBlocked(permission: String): Boolean = saved.getBoolean("permission/blocked/$permission", false)

    fun setPermissionBlocked(permission: String, blocked: Boolean) {
        if (permissionBlocked(permission) == blocked) return
        saved.edit { putBoolean("permission/blocked/$permission", blocked) }
    }

    val launchComputer: String? get() = saved.getString("launch/computer", null)
    val lastAccount: String? get() = saved.getString("launch/account", null)
    fun launchFolder(computer: String): String? = saved.getString("launch/folder/$computer", null)

    fun launched(computer: String, folder: String?) {
        saved.edit {
            putString("launch/computer", computer)
            putString("launch/folder/$computer", folder)
        }
    }

    fun account(user: String?) {
        if (lastAccount == user) return
        saved.edit {
            saved.all.keys.filter { it.startsWith("launch/") }.forEach(::remove)
            putString("launch/account", user)
            remove("browser/history")
            remove("canvas/closed")
        }
        browserHistory.value = emptyList()
        state.value = state.value.copy(closedCanvas = emptySet())
    }

    fun canvasPart(session: String, part: String, open: Boolean, changed: Long = 0) {
        val prefix = "$session/$part/"
        update {
            val remaining = it.closedCanvas.filterNot { key -> key.startsWith(prefix) }.toSet()
            val closed = if (open) remaining else remaining + "$prefix$changed"
            it.copy(closedCanvas = closed.toList().takeLast(512).toSet())
        }
    }

    fun browsed(title: String, address: String) {
        if (address.isBlank() || address == "about:blank" || address.length > 8192) return
        val page = BrowserPage(title.take(256).ifBlank { address }, address)
        if (browserHistory.value.firstOrNull() == page) return
        val next = (listOf(page) + browserHistory.value.filter { it.address != address }).take(100)
        saved.edit { putString("browser/history", RuntimeJson.encodeToString(next)) }
        browserHistory.value = next
    }

    fun update(change: (Preferences) -> Preferences) {
        val next = change(state.value)
        if (next == state.value) return
        saved.edit {
            putString("appearance", next.appearance)
            putString("appFont", next.appFont)
            putInt("appTextIncrease", next.appTextIncrease)
            putString("epaper", next.epaper)
            putBoolean("booxFastPen", next.booxFastPen)
            putInt("textSize", next.textSize)
            putBoolean("keepScreenOn", next.keepScreenOn)
            putBoolean("lock", next.lock)
            putStringSet("disabledViewers", next.disabledViewers)
            putBoolean("documentPages", next.documentPages)
            putBoolean("documentDark", next.documentDark)
            putStringSet("canvas/closed", next.closedCanvas)
            putBoolean("notifications", next.notifications)
            putBoolean("summaryFirst", next.summaryFirst)
            putString("barLayout", next.barLayout)
        }
        state.value = next
    }

    companion object {
        const val FILE = "kodosi-preferences"
    }
}
