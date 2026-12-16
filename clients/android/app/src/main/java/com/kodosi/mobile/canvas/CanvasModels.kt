package com.kodosi.mobile.canvas

import com.kodosi.mobile.runtime.NativeRuntime
import com.kodosi.mobile.runtime.string
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonObject

@Serializable
data class Canvas(
    val items: List<CanvasItem> = emptyList(),
    val browser: CanvasBrowser? = null,
    val screen: CanvasScreen? = null,
    val open: CanvasOpen? = null,
    val change: CanvasOpen? = null,
    val home: String = "",
    val desktopRevision: Long? = null
) {
    val latestNotice: CanvasOpen? get() = listOfNotNull(open, change).maxByOrNull { it.at }

    fun partChanges(): Map<String, Long> = buildMap {
        items.maxOfOrNull { it.changed }?.let { put("files", it) }
        browser?.let { put("browser", it.changed) }
        if (screen != null) put("screen", 0L)
    }

    fun shownAt(link: String): String? = NativeRuntime.canvasLink(
        link.encodeToByteArray(),
        home.encodeToByteArray(),
        items.joinToString("\n") { it.key }.encodeToByteArray(),
        browser?.tabs.orEmpty().joinToString("\n") { it.url }.encodeToByteArray()
    )?.decodeToString()?.ifEmpty { null }

    fun availableFile(key: String): CanvasItem? = items.firstOrNull { it.key == key && it.available }

    fun shownFileTarget(value: String, workingDir: String? = null): CanvasItem? {
        items.firstOrNull { it.key == value }?.let { return it.takeIf { file -> file.available } }
        if (value.isBlank()) return null
        if ('/' in value || '\\' in value) {
            val dir = workingDir?.trimEnd('/', '\\')?.takeIf(String::isNotBlank) ?: return null
            val cleaned = value.removePrefix("./").removePrefix(".\\")
            if (cleaned.startsWith('/') || cleaned.startsWith('\\') || ".." in cleaned.split('/', '\\')) return null
            val sep = if ('\\' in dir && '/' !in dir) '\\' else '/'
            val full = "$dir$sep${cleaned.replace(if (sep == '/') '\\' else '/', sep)}"
            return items.firstOrNull { it.key == full }?.takeIf { it.available }
        }
        return items.singleOrNull {
            it.name == value || it.key.substringAfterLast('/').substringAfterLast('\\') == value
        }
            ?.takeIf { it.available }
    }

    fun shownSection(step: JsonObject): String? {
        val target = (step["target"] as? JsonObject)?.takeIf { step.string("action") == "show" } ?: return null
        val value = target.string("value")?.takeIf(String::isNotBlank) ?: return null
        return when (target.string("kind")) {
            "url" -> "browser".takeIf { browser != null }

            "tool" -> when (value) {
                "browser" -> value.takeIf { browser != null }
                "screen", "window" -> "screen".takeIf { screen != null }
                else -> null
            }

            else -> null
        }
    }

    fun shownFile(chosen: String?): CanvasItem? =
        items.firstOrNull { it.key == chosen } ?: items.maxByOrNull { it.changed }

    fun openKey(at: String?, closed: Set<String>): String {
        if (at == "browser" || at == "screen" || items.any { it.key == at }) return at!!
        val parts = partChanges()
        val showing = parts.filterKeys { it !in closed }
        val part = (showing.ifEmpty { parts }).maxByOrNull { it.value }?.key ?: "browser"
        return if (part == "files") items.maxBy { it.changed }.key else part
    }
}

@Serializable
data class CanvasScreen(val shared: Boolean = false)

fun canvasPart(key: String): String = if (key == "browser" || key == "screen") key else "files"

@Serializable
data class CanvasOpen(val key: String, val at: Long)

@Serializable
data class CanvasItem(
    val key: String,
    val name: String,
    val kind: String,
    val view: String? = null,
    val revision: Long,
    val bytes: Long,
    val changed: Long,
    val missing: Boolean = false
) {
    val available: Boolean get() = !missing && key.isNotEmpty() && key != "browser" && key != "screen"
}

@Serializable
data class CanvasBrowser(
    val state: String,
    val changed: Long,
    val tabs: List<BrowserTab> = emptyList(),
    val getting: Int? = null,
    val doing: JsonObject? = null,
    val highlight: JsonObject? = null,
    val problem: String? = null,
    val ownSignIns: Boolean = false
)

@Serializable
data class BrowserTab(val id: String, val title: String, val url: String, val active: Boolean = false)

@Serializable
data class BrowserPage(val title: String, val address: String)
