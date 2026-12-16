package com.kodosi.mobile.canvas

import android.graphics.BitmapFactory
import android.graphics.SurfaceTexture
import android.util.Base64
import android.view.Surface
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import com.kodosi.mobile.runtime.RuntimeJson
import com.kodosi.mobile.runtime.decimal
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.runtime.flag
import com.kodosi.mobile.runtime.number
import com.kodosi.mobile.runtime.objects
import com.kodosi.mobile.runtime.string
import kotlin.math.nextDown
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.TimeMark
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.decodeFromJsonElement

data class Placement(val sourceWidth: Float, val sourceHeight: Float, val look: FrameRegion) {
    fun fit(viewWidth: Float, viewHeight: Float): Float = minOf(viewWidth / look.width, viewHeight / look.height)

    fun translation(viewWidth: Float, viewHeight: Float): Offset =
        Offset((sourceWidth - look.width) / 2 - look.x, (sourceHeight - look.height) / 2 - look.y) *
            fit(viewWidth, viewHeight)

    internal fun trackpadPoint(
        pointer: Offset?,
        delta: Offset,
        viewWidth: Float,
        viewHeight: Float,
        panning: Boolean
    ): Offset? {
        val scale = fit(viewWidth, viewHeight)
        val left = maxOf(look.x, 0f)
        val top = maxOf(look.y, 0f)
        val right = minOf(look.x + look.width, sourceWidth)
        val bottom = minOf(look.y + look.height, sourceHeight)
        if (scale <= 0 || left >= right || top >= bottom) return null
        val start = pointer?.takeIf { it.x in left..<right && it.y in top..<bottom }
            ?: Offset((left + right) / 2, (top + bottom) / 2)

        // Leave half a pixel inside the far edge for rounding on the trip through view coordinates.
        fun limit(value: Float, low: Float, high: Float, extent: Float): Float =
            if (panning) value.coerceIn(0f, maxOf(0f, extent - 0.5f)) else value.coerceIn(low, maxOf(low, high - 0.5f))
        return Offset(
            limit(start.x + delta.x / scale, left, right, sourceWidth),
            limit(start.y + delta.y / scale, top, bottom, sourceHeight)
        )
    }

    fun viewPoint(point: Offset, viewWidth: Float, viewHeight: Float): Offset {
        val fit = fit(viewWidth, viewHeight)
        return Offset(
            (viewWidth - look.width * fit) / 2 + (point.x - look.x) * fit,
            (viewHeight - look.height * fit) / 2 + (point.y - look.y) * fit
        )
    }

    fun viewRect(region: FrameRegion, viewWidth: Float, viewHeight: Float): FrameRegion {
        val origin = viewPoint(Offset(region.x, region.y), viewWidth, viewHeight)
        val fit = fit(viewWidth, viewHeight)
        return FrameRegion(origin.x, origin.y, region.width * fit, region.height * fit)
    }

    fun sourcePoint(x: Float, y: Float, viewWidth: Float, viewHeight: Float, clamped: Boolean): Offset? {
        val fit = fit(viewWidth, viewHeight)
        if (fit <= 0 || sourceWidth <= 0 || sourceHeight <= 0) return null
        var sourceX = look.x + (x - (viewWidth - look.width * fit) / 2) / fit
        var sourceY = look.y + (y - (viewHeight - look.height * fit) / 2) / fit
        if (clamped) {
            sourceX = sourceX.coerceIn(0f, sourceWidth.nextDown())
            sourceY = sourceY.coerceIn(0f, sourceHeight.nextDown())
        }
        if (sourceX !in 0f..<sourceWidth || sourceY !in 0f..<sourceHeight) return null
        return Offset(sourceX, sourceY)
    }
}

internal data class VideoZoom(val scale: Float = 1f, private val center: Offset = Offset.Zero) {
    fun placement(width: Float, height: Float, viewWidth: Float, viewHeight: Float): Placement? {
        if (width <= 0 || height <= 0 || viewWidth <= 0 || viewHeight <= 0) return null
        if (scale == 1f) return Placement(width, height, FrameRegion(0f, 0f, width, height))
        val fit = minOf(viewWidth / width, viewHeight / height) * scale
        val w = minOf(viewWidth / fit, width)
        val h = minOf(viewHeight / fit, height)
        return Placement(
            width,
            height,
            FrameRegion((center.x - w / 2).coerceIn(0f, width - w), (center.y - h / 2).coerceIn(0f, height - h), w, h)
        )
    }

    // Only follow the edge the finger is moving towards. Taps and movement
    // parallel to the edge leave the view still on that axis.
    fun following(point: Offset, delta: Offset, before: Placement): VideoZoom {
        val look = before.look
        val margin = minOf(look.width, look.height) / 20
        fun shift(position: Float, movement: Float, low: Float, high: Float, end: Float): Float = when {
            movement < 0 -> maxOf(-low, minOf(0f, position - margin - low))
            movement > 0 -> maxOf(0f, minOf(end - high, position + margin - high))
            else -> 0f
        }
        val dx = shift(point.x, delta.x, look.x, look.x + look.width, before.sourceWidth)
        val dy = shift(point.y, delta.y, look.y, look.y + look.height, before.sourceHeight)
        if (dx == 0f && dy == 0f) return this
        return VideoZoom(scale, Offset(look.x + look.width / 2 + dx, look.y + look.height / 2 + dy))
    }

    fun moved(
        before: Placement,
        viewWidth: Float,
        viewHeight: Float,
        from: Offset,
        to: Offset,
        factor: Float,
        maximum: Float
    ): VideoZoom {
        val next = (scale * factor).coerceIn(1f, maximum)
        if (next == 1f) return VideoZoom()
        val held = before.sourcePoint(from.x, from.y, viewWidth, viewHeight, clamped = true) ?: return this
        val fit = minOf(viewWidth / before.sourceWidth, viewHeight / before.sourceHeight) * next
        return VideoZoom(next, held - (to - Offset(viewWidth / 2, viewHeight / 2)) / fit)
    }
}

class ScreenFeed(
    pipes: VideoPipes,
    session: String,
    scope: CoroutineScope,
    decoders: List<JsonObject>,
    val run: String? = null
) : VideoFeed(pipes, session, if (run == null) "screen" else WINDOW_PIPE, scope, decoders, textureBacked = true) {
    internal val generation = MutableStateFlow<Long?>(null)
    internal val windowMark = MutableStateFlow<DesktopState.Marker?>(null)
    internal val windowClicks = MutableStateFlow(0)
    internal val followsAgent = MutableStateFlow(false)

    @Volatile
    internal var authorization: Long? = null

    override val writer: Long?
        get() = authorization?.takeIf { generation.value == null || generation.value == it }
    data class Source(val kind: String, val id: Long)

    data class Display(val id: Long)

    data class Window(val id: Long, val app: String, val title: String)

    data class Pointer(val x: Float, val y: Float, val shape: String)

    data class Shape(
        val image: ImageBitmap,
        val hotspotX: Float,
        val hotspotY: Float,
        val width: Float,
        val height: Float
    )

    data class Access(val screen: Boolean, val input: Boolean)

    enum class Away { LOCKED, ASLEEP, ANOTHER_ACCOUNT }

    private data class Size(val width: Float, val height: Float)

    val displays: StateFlow<List<Display>>
        field = MutableStateFlow(emptyList<Display>())
    val windows: StateFlow<List<Window>>
        field = MutableStateFlow(emptyList<Window>())
    val source: StateFlow<Source?>
        field = MutableStateFlow<Source?>(null)
    internal val aiming = MutableStateFlow<Offset?>(null)
    private val remote = RemotePointers<Pointer?>(null)
    val pointer = remote.shown
    val shapes: StateFlow<Map<String, Shape>>
        field = MutableStateFlow(emptyMap<String, Shape>())
    val access: StateFlow<Access?>
        field = MutableStateFlow<Access?>(null)
    val away: StateFlow<Away?>
        field = MutableStateFlow<Away?>(null)

    val control: StateFlow<Boolean>
        field = MutableStateFlow(true)

    internal val zoom: StateFlow<VideoZoom>
        field = MutableStateFlow(VideoZoom())

    val placing: StateFlow<Long>
        field = MutableStateFlow(0L)
    private val size = MutableStateFlow<Size?>(null)

    @Volatile
    private var view = Size(0f, 0f)

    private var sentLook: FrameRegion? = null
    private val time = pipes.time
    private var lookSent: TimeMark? = null
    private var looking: Job? = null

    private var texture: SurfaceTexture? = null
    private var output: Surface? = null
    private var viewed = false
    private var dropped = false

    fun placement(viewWidth: Float, viewHeight: Float): Placement? {
        val size = size.value ?: return null
        if (size.width <= 0 || size.height <= 0 || viewWidth <= 0 || viewHeight <= 0) return null
        if (!control.value && run == null) {
            return Placement(size.width, size.height, region.value ?: FrameRegion(0f, 0f, size.width, size.height))
        }
        return zoom.value.placement(size.width, size.height, viewWidth, viewHeight)
    }

    internal fun trackpadPoint(delta: Offset, viewWidth: Float, viewHeight: Float): Offset? {
        val before = placement(viewWidth, viewHeight) ?: return null
        val start = aiming.value ?: remote.latest?.let { Offset(it.x, it.y) }
        val panning = control.value && zoom.value.scale > 1f
        val point = before.trackpadPoint(start, delta, viewWidth, viewHeight, panning) ?: return null
        if (delta != Offset.Zero) aiming.value = point
        if (panning && delta != Offset.Zero) {
            val next = zoom.value.following(point, delta, before)
            if (next != zoom.value) {
                zoom.value = next
                view = Size(viewWidth, viewHeight)
                execute { sendLook() }
                return placement(viewWidth, viewHeight)?.viewPoint(point, viewWidth, viewHeight)
            }
        }
        return before.viewPoint(point, viewWidth, viewHeight)
    }

    internal fun move(from: Offset, to: Offset, factor: Float, viewWidth: Float, viewHeight: Float) {
        val before = placement(viewWidth, viewHeight) ?: return
        followsAgent.value = false
        val most = maxOf(1f, CLOSEST / minOf(viewWidth / before.sourceWidth, viewHeight / before.sourceHeight))
        val next = zoom.value.moved(before, viewWidth, viewHeight, from, to, factor, most)
        if (next == zoom.value) return
        zoom.value = next
        view = Size(viewWidth, viewHeight)
        execute { sendLook(interacting = true) }
    }

    fun showWhole() {
        followsAgent.value = false
        if (zoom.value.scale <= 1f) return
        zoom.value = VideoZoom()
        execute { sendLook(interacting = true) }
    }

    internal fun followMark(mark: DesktopState.Marker, width: Float, height: Float, density: Float) {
        if (!followsAgent.value || control.value || run == null) return
        val before = placement(width, height) ?: return
        val x = before.sourceWidth / 10000f
        val y = before.sourceHeight / 10000f
        val fit = minOf(width / before.sourceWidth, height / before.sourceHeight)
        val readable = minOf(CLOSEST, 1.85f * density, width / (mark.width * x + 96), height / (mark.height * y + 128))
        zoom.value = VideoZoom(
            (readable / fit).coerceIn(1f, 4f),
            Offset((mark.x + mark.width / 2) * x, (mark.y + mark.height / 2) * y)
        )
    }

    fun show(source: Source) = execute { post(fields("type" to "show", "source" to source.json)) }

    override fun opened() {
        sentLook = null
        lookSent = null
    }

    override fun disconnected() {
        generation.value = null
        windowMark.value = null
        followsAgent.value = false
        looking?.cancel()
        looking = null
        aiming.value = null
        remote.replace(null)
    }

    override val takesInput: Boolean
        get() = (run == null || (writer != null && live.value)) && liveOrUnstarted && away.value == null &&
            access.value?.screen != false && access.value?.input != false

    override fun watched() = sendLook()

    override fun settled(width: Int, height: Int) {
        view = Size(width.toFloat(), height.toFloat())
        sendLook()
    }

    private fun sendLook(interacting: Boolean = false) {
        val source = source.value ?: return
        if (run != null && !control.value) return
        if (!watching || (!control.value && !interacting)) return
        val claim = !control.value
        if (claim) control.value = true
        val framing = zoom.value
        val look = size.value?.takeIf { framing.scale > 1f }?.let {
            framing.placement(it.width, it.height, view.width, view.height)?.look
        }
        if (!claim && look == sentLook) return
        val wait = lookSent?.let { LOOK_MS.milliseconds - it.elapsedNow() }
        if (!claim && wait != null && wait.isPositive()) {
            // One wakeup sends the latest view, even through a continuous drag.
            if (looking != null) return
            looking = work.launch {
                delay(wait)
                looking = null
                sendLook()
            }
            return
        }
        looking?.cancel()
        looking = null
        sentLook = look
        lookSent = time.markNow()
        post(fields("type" to "look", "source" to source.json, "region" to look?.json, "claim" to claim))
    }

    private fun JsonObject.pointerAt(key: String) = (this[key] as? JsonObject)?.let { at ->
        val shape = (at["shape"] as? JsonPrimitive)?.content ?: return@let null
        Pointer(at.decimal("x")?.toFloat() ?: 0f, at.decimal("y")?.toFloat() ?: 0f, shape)
    }

    override fun take(message: JsonObject) {
        if ("windowMark" in message) {
            if (run != null) {
                windowMark.value = (message["windowMark"] as? JsonObject)?.let {
                    runCatching { RuntimeJson.decodeFromJsonElement<DesktopState.Marker>(it) }.getOrNull()
                }
            }
            return
        }
        if ("move" in message) {
            val move = message.pointerAt("move")
            if (move == null) remote.replace(null) else remote.move(move)
            return
        }
        (message["sources"] as? JsonObject)?.let { sources ->
            displays.value = sources.objects("displays").mapNotNull { display -> display.number("id")?.let(::Display) }
            windows.value = sources.objects("windows").mapNotNull { window ->
                val id = window.number("id") ?: return@mapNotNull null
                Window(id, window.string("app").orEmpty(), window.string("title").orEmpty())
            }
        }
        val shown = (message["source"] as? JsonObject)?.let { shown ->
            val kind = shown.string("kind") ?: return@let null
            shown.number("id")?.let { Source(kind, it) }
        }
        val width = message.decimal("width")?.toFloat() ?: 0f
        val height = message.decimal("height")?.toFloat() ?: 0f
        if (shown != source.value) {
            aiming.value = null
            source.value = shown
            zoom.value = VideoZoom()
            sentLook = null
        }
        val measured = Size(width, height)
        if (measured != size.value) {
            size.value = measured
            placing.value++
        }
        remote.replace(message.pointerAt("pointer"))
        (message["access"] as? JsonObject)?.let { access.value = Access(it.flag("screen"), it.flag("input")) }
        away.value = when (message.string("away")) {
            "locked" -> Away.LOCKED
            "asleep" -> Away.ASLEEP
            "anotherAccount" -> Away.ANOTHER_ACCOUNT
            else -> null
        }
        if (away.value != null || access.value?.screen == false) stale()
        val controlled = control.value
        control.value = message.flag("control")
        if (run != null) {
            val current = message.number("generation")?.takeIf { control.value }
            if (generation.value != current) {
                generation.value = current
                if (current != null) {
                    followsAgent.value = false
                }
            }
        }
        if (controlled && !control.value) {
            looking?.cancel()
            looking = null
            aiming.value = null
        } else if (!controlled && control.value) {
            sendLook()
        }
        if (run != null) return
        val arrived = message.objects("shapes").mapNotNull(::shape)
        if (arrived.isNotEmpty()) {
            val next = LinkedHashMap(shapes.value)
            for ((id, picture) in arrived) {
                next.remove(id)
                next[id] = picture
            }
            while (next.size > MAX_SHAPES) {
                val oldest = next.keys.firstOrNull() ?: break
                next.remove(oldest)
            }
            shapes.value = next
        }
    }

    fun clipboard(text: String) = execute {
        if (run == null && takesInput) post(fields("type" to "clipboard", "text" to text))
    }

    internal fun textureMade(made: SurfaceTexture, width: Int, height: Int, density: Float) {
        if (texture === made) {
            viewed = true
            resize(width, height, density)
            return
        }
        if (!viewed) release()
        output?.let { previous -> detachAsync(previous, previous::release) }
        texture = made
        viewed = true
        output = Surface(made).also { surface(it, width, height, density) }
    }

    internal fun keptTexture(): SurfaceTexture? = texture?.takeUnless { viewed }?.also { viewed = true }

    internal fun textureUpdated(shown: SurfaceTexture) {
        if (shown === texture && viewed) presented(shown.timestamp)
    }

    internal fun textureLeft(left: SurfaceTexture) {
        if (left !== texture) {
            execute { left.release() }
            return
        }
        viewed = false
        if (dropped) release()
    }

    override fun freeStill() {
        if (!viewed) release()
    }

    override fun close() {
        dropped = true
        super.close()
    }

    private fun release() {
        val kept = texture ?: return
        texture = null
        val oldOutput = checkNotNull(output)
        output = null
        detachAsync(oldOutput) {
            oldOutput.release()
            kept.release()
        }
    }

    private fun shape(shape: JsonObject): Pair<String, Shape>? {
        val id = (shape["id"] as? JsonPrimitive)?.content ?: return null
        val bytes =
            runCatching { Base64.decode(shape.string("png").orEmpty(), Base64.DEFAULT) }.getOrNull() ?: return null
        val image = BitmapFactory.decodeByteArray(bytes, 0, bytes.size)?.asImageBitmap() ?: return null
        return id to Shape(
            image,
            shape.decimal("x")?.toFloat() ?: 0f,
            shape.decimal("y")?.toFloat() ?: 0f,
            shape.decimal("width")?.toFloat() ?: 0f,
            shape.decimal("height")?.toFloat() ?: 0f
        )
    }

    private val Source.json: JsonObject get() = fields("kind" to kind, "id" to id)

    private val FrameRegion.json: JsonObject get() = fields("x" to x, "y" to y, "width" to width, "height" to height)

    private companion object {
        const val LOOK_MS = 200L

        const val CLOSEST = 8f

        const val MAX_SHAPES = 256
    }
}
