package com.kodosi.mobile

import android.content.Context
import android.content.SharedPreferences
import androidx.core.content.edit
import com.kodosi.mobile.canvas.CanvasItem
import com.kodosi.mobile.canvas.VisitedPage
import com.kodosi.mobile.runtime.RuntimeJson
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow

enum class Appearance { SYSTEM, LIGHT, DARK }

enum class AppFont { SYSTEM, KODOSI }

/** Whether the app draws for electronic paper. */
enum class EpaperChoice { AUTOMATIC, ON, OFF }

data class Preferences(
    val savedAppearance: Appearance?,
    val appFont: AppFont,
    val appTextIncrease: Int,
    val epaper: EpaperChoice,
    val textSize: Int,
    val keepScreenOn: Boolean,
    val lock: Boolean,
    val disabledViewers: Set<CanvasItem.View>,
    val documentPages: Boolean,
    val documentDark: Boolean,
    val notifications: Boolean,
    val summaryFirst: Boolean,
    val groupUnreads: Boolean,
    val barLayout: String
) {
    val appearance: Appearance
        get() = savedAppearance ?: if (drawsForEpaper()) Appearance.SYSTEM else Appearance.DARK
}

private val Enum<*>.saved: String get() = name.lowercase()

private inline fun <reified Choice : Enum<Choice>> SharedPreferences.choice(key: String): Choice? {
    val saved = getString(key, null)
    return enumValues<Choice>().firstOrNull { it.saved == saved }
}

private inline fun <reified Choice : Enum<Choice>> SharedPreferences.choices(key: String): Set<Choice> {
    val saved = getStringSet(key, null).orEmpty()
    return enumValues<Choice>().filter { it.saved in saved }.toSet()
}

class AppPreferences(context: Context) {
    private val saved = context.getSharedPreferences(FILE, Context.MODE_PRIVATE)
    val state: StateFlow<Preferences>
        field = MutableStateFlow(
            Preferences(
                saved.choice<Appearance>("appearance"),
                saved.choice<AppFont>("appFont") ?: AppFont.SYSTEM,
                saved.getInt("appTextIncrease", 0).coerceIn(0, 40),
                saved.choice<EpaperChoice>("epaper") ?: EpaperChoice.AUTOMATIC,
                saved.getInt("textSize", 0),
                saved.getBoolean("keepScreenOn", false),
                saved.getBoolean("lock", false),
                saved.choices<CanvasItem.View>("disabledViewers"),
                saved.getBoolean("documentPages", true),
                saved.getBoolean("documentDark", true),
                saved.getBoolean("notifications", true),
                saved.getBoolean("summaryFirst", false),
                saved.getBoolean("groupUnreads", false),
                saved.getString("barLayout", null) ?: BarLayout().saved
            )
        )
    val browserHistory: StateFlow<List<VisitedPage>>
        field = MutableStateFlow(
            runCatching {
                RuntimeJson.decodeFromString<List<VisitedPage>>(saved.getString("browser/history", "[]").orEmpty())
            }
                .getOrDefault(emptyList())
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

    /** The computer that the person chose last for a new session. */
    var launchComputer: String?
        get() = saved.getString("launch/computer", null)
        set(computer) = saved.edit { putString("launch/computer", computer) }
    val lastAccount: String? get() = saved.getString("launch/account", null)

    fun account(user: String?) {
        if (lastAccount == user) return
        saved.edit {
            saved.all.keys.filter { it.startsWith("launch/") }.forEach(::remove)
            putString("launch/account", user)
            remove("browser/history")
        }
        browserHistory.value = emptyList()
    }

    fun browsed(profile: String, title: String, address: String) {
        if (address.isBlank() || address == "about:blank" || address.length > 8192) return
        val page = VisitedPage(profile, title.take(256).ifBlank { address }, address)
        if (browserHistory.value.firstOrNull() == page) return
        val others = browserHistory.value.filter { it.profile != profile || it.address != address }
        val next = (listOf(page) + others).take(300)
        saved.edit { putString("browser/history", RuntimeJson.encodeToString(next)) }
        browserHistory.value = next
    }

    fun update(change: (Preferences) -> Preferences) {
        val next = change(state.value)
        if (next == state.value) return
        saved.edit {
            putString("appearance", next.savedAppearance?.saved)
            putString("appFont", next.appFont.saved)
            putInt("appTextIncrease", next.appTextIncrease)
            putString("epaper", next.epaper.saved)
            putInt("textSize", next.textSize)
            putBoolean("keepScreenOn", next.keepScreenOn)
            putBoolean("lock", next.lock)
            putStringSet("disabledViewers", next.disabledViewers.map { it.saved }.toSet())
            putBoolean("documentPages", next.documentPages)
            putBoolean("documentDark", next.documentDark)
            putBoolean("notifications", next.notifications)
            putBoolean("summaryFirst", next.summaryFirst)
            putBoolean("groupUnreads", next.groupUnreads)
            putString("barLayout", next.barLayout)
        }
        state.value = next
    }

    companion object {
        const val FILE = "kodosi-preferences"
    }
}
