package com.kodosi.mobile.canvas

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.util.Base64
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.runtime.objects
import com.kodosi.mobile.runtime.string
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.contentOrNull

class BrowserFeed(pipes: VideoPipes, session: String, scope: CoroutineScope, decoders: List<JsonObject>) :
    VideoFeed(pipes, session, "browser", scope, decoders) {
    internal val files = BrowserFiles()
    val window: StateFlow<JsonObject>
        field = MutableStateFlow(fields())
    val icons: StateFlow<Map<String, ImageBitmap>>
        field = MutableStateFlow(emptyMap<String, ImageBitmap>())

    val still: StateFlow<Bitmap?>
        field = MutableStateFlow<Bitmap?>(null)
    val dismissedHighlight: StateFlow<Long?>
        field = MutableStateFlow<Long?>(null)

    fun dismissHighlight(at: Long) {
        dismissedHighlight.value = at
    }

    internal fun keep(picture: Bitmap) {
        still.value = picture
    }

    override fun freeStill() {
        still.value = null
    }

    override fun watchRequest(request: JsonObject) = files.watch(request)

    override fun disconnected() = files.disconnected()

    override fun take(message: JsonObject) {
        files.received(message["chooser"] as? JsonObject)
        val changed = message["icons"] as? JsonObject
        if (!changed.isNullOrEmpty() || (icons.value.isNotEmpty() && message["tabs"] != window.value["tabs"])) {
            keepIcons(message)
        }
        window.value = if ("copied" in message || "icons" in message || "chooser" in message) {
            JsonObject(message - setOf("copied", "icons", "chooser"))
        } else {
            message
        }
    }

    private fun keepIcons(state: JsonObject) {
        val kept = icons.value.toMutableMap()
        (state["icons"] as? JsonObject)?.forEach { (tab, png) ->
            val bytes = runCatching { Base64.decode((png as? JsonPrimitive)?.contentOrNull.orEmpty(), Base64.DEFAULT) }
                .getOrNull()
            val icon = bytes?.takeIf { it.isNotEmpty() }?.let { BitmapFactory.decodeByteArray(it, 0, it.size) }
            if (icon == null) kept.remove(tab) else kept[tab] = icon.asImageBitmap()
        }
        val open = state.objects("tabs").mapNotNull { it.string("id") }.toSet()
        kept.keys.retainAll(open)
        if (kept != icons.value) icons.value = kept
    }
}
