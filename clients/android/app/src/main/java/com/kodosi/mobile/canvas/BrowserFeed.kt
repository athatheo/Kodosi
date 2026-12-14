package com.kodosi.mobile.canvas

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.util.Base64
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.core.graphics.createBitmap
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.runtime.number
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
    internal val sound: StateFlow<BrowserSound?>
        field = MutableStateFlow<BrowserSound?>(null)
    private var nextListener = 0
    val window: StateFlow<JsonObject>
        field = MutableStateFlow(fields())
    private val remote = RemotePointers(emptyMap<String, JsonObject>())
    val pointers = remote.shown
    val icons: StateFlow<Map<String, ImageBitmap>>
        field = MutableStateFlow(emptyMap<String, ImageBitmap>())

    val still: StateFlow<Bitmap?>
        field = MutableStateFlow<Bitmap?>(null)
    val dismissedHighlight: StateFlow<Long?>
        field = MutableStateFlow<Long?>(null)

    fun dismissHighlight(at: Long) {
        dismissedHighlight.value = at
    }

    // Pause and surface destruction can request the same copy. PixelCopy
    // owns the destination until it calls back on the main thread.
    private var copying: Bitmap? = null

    internal fun beginStill(width: Int, height: Int): Bitmap? {
        if (copying != null || width < 2 || height < 2) return null
        return createBitmap(width / 2, height / 2).also { copying = it }
    }

    internal fun finishStill(picture: Bitmap, success: Boolean) {
        val current = copying === picture
        if (current) copying = null
        if (current && success) still.value = picture else picture.recycle()
    }

    override fun freeStill() {
        copying = null
        still.value = null
    }

    override fun watchRequest(request: JsonObject) = files.watch(request)

    fun toggleSound(context: Context) = execute {
        if (sound.value != null) {
            mute()
            return@execute
        }
        val selection = window.value.number("selection") ?: return@execute
        if (!watching) return@execute
        val listener = ++nextListener
        sound.value = BrowserSound.listen(listener, work, context) {
            execute { if (sound.value?.stream == listener) mute() }
        }
        post(fields("type" to "listen", "selection" to selection, "stream" to listener.toUInt().toLong()))
    }

    fun stopListening() = execute { mute() }

    private fun mute() {
        val listener = sound.value ?: return
        sound.value = null
        listener.close()
        if (watching) post(fields("type" to "listen", "selection" to window.value.number("selection")))
    }

    override fun disconnected() {
        mute()
        window.value = JsonObject(window.value - "selection")
        remote.replace(emptyMap())
        files.disconnected()
    }

    override fun take(message: JsonObject) {
        val motion = "motion" in message
        val positions = buildMap {
            if (motion) putAll(remote.latest)
            for (pointer in message.objects(if (motion) "motion" else "pointers")) {
                val viewer = pointer.string("viewer") ?: continue
                put(viewer, pointer)
            }
        }
        if (motion) return remote.move(positions)
        remote.replace(positions)
        if (window.value["selection"] != message["selection"]) mute()
        files.received(message["chooser"] as? JsonObject)
        val changed = message["icons"] as? JsonObject
        if (!changed.isNullOrEmpty() || (icons.value.isNotEmpty() && message["tabs"] != window.value["tabs"])) {
            keepIcons(message)
        }
        window.value = JsonObject(message - setOf("copied", "icons", "chooser", "pointers"))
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
