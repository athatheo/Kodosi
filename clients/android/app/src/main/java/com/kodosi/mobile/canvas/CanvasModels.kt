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
    val home: String = ""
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

    fun shownBy(step: JsonObject): String? {
        val target = (step["target"] as? JsonObject)?.takeIf { step.string("action") == "show" } ?: return null
        val value = target.string("value")
        return when (target.string("kind")) {
            "file" -> items.filter { it.name == value }.maxByOrNull { it.changed }?.key

            "url" -> "browser".takeIf { browser != null }

            "tool" -> if (value ==
                "browser"
            ) {
                "browser".takeIf { browser != null }
            } else {
                "screen".takeIf { screen != null }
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
)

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
