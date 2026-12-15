package com.kodosi.mobile.notes

import android.graphics.Color
import android.graphics.Rect
import android.graphics.RectF
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.util.Log
import android.view.View
import com.onyx.android.sdk.api.device.epd.EpdController
import com.onyx.android.sdk.api.device.epd.UpdateMode
import com.onyx.android.sdk.data.note.TouchPoint
import com.onyx.android.sdk.device.Device
import com.onyx.android.sdk.pen.EpdPenManager
import com.onyx.android.sdk.pen.RawInputCallback
import com.onyx.android.sdk.pen.RawInputReader
import com.onyx.android.sdk.pen.data.TouchPointList
import com.onyx.android.sdk.pen.style.StrokeStyle
import java.util.concurrent.ConcurrentLinkedQueue
import kotlin.math.ceil

private val InkTool.panelStyle: Int?
    get() = when (this) {
        InkTool.PEN -> StrokeStyle.FOUNTAIN
        InkTool.FINELINER -> StrokeStyle.PENCIL
        InkTool.MARKER -> StrokeStyle.MARKER
        InkTool.ERASER -> StrokeStyle.SOFT_ERASER
        InkTool.LINE, InkTool.WEB -> null
    }

internal class BooxStroke(points: List<TouchPoint>, scale: Float, maxPressure: Float? = null) {
    val bounds = Rect()
    val samples = buildString(points.size * 16) {
        var lastX = Float.NaN
        var lastY = Float.NaN
        for (point in points) {
            val x = point.x
            val y = point.y
            if (!x.isFinite() || !y.isFinite() || (x == lastX && y == lastY)) continue
            // The page nib reaches the selected width at half pressure. Zero denotes a fixed-width nib.
            val force = if (maxPressure != null && point.pressure.isFinite()) {
                (0.5 * point.pressure / maxPressure).coerceIn(1.0 / 255, 0.5)
            } else {
                0.0
            }
            bounds.union(x.toInt(), y.toInt(), x.toInt() + 1, y.toInt() + 1)
            appendSample(x.toDouble(), y.toDouble(), force, scale)
            lastX = x
            lastY = y
        }
    }
}

internal class BooxPen private constructor(private val view: InkLayer) : RawInputCallback() {
    private val reader = RawInputReader()
    private val main = Handler.createAsync(Looper.getMainLooper())
    private val opening = SystemClock.uptimeMillis()
    private val arming = Runnable { arm() }
    private val pressure = EpdController.getMaxTouchPressure().also { check(it.isFinite() && it > 0) }
    private val pending = ConcurrentLinkedQueue<() -> Unit>()
    private val deliver = Runnable { while (true) (pending.poll() ?: break).invoke() }
    private val dirty = Rect()

    @Volatile
    private var ink: InkState? = null

    @Volatile
    private var contact: InkState? = null
    private var started = false

    private fun open() {
        reader.setHostView(view)
        reader.setRawInputCallback(this)
        reader.setPenUpRefreshEnabled(false)
        reader.setPostInputEvent(false)
        reader.enableSideBtnErase(true)
        reader.start()
    }

    private fun arm() {
        val state = ink ?: return
        if (current !== this || started) return
        if (!view.isShown || !view.hasWindowFocus()) return stop(view)
        runCatching {
            // DRAWING can take the stylus away from Android. Never enter it without a live reader.
            if (!reader.isFdValid) {
                val elapsed = SystemClock.uptimeMillis() - opening
                check(elapsed < OPEN_MILLIS) { "BOOX pen reader did not open." }
                main.postDelayed(arming, minOf(1L + elapsed / 4, 16L))
                return
            }
            if (view.drawingWithAndroid) {
                view.postOnAnimation(arming)
                return
            }
            started = true
            EpdController.setScreenHandWritingPenState(view, EpdPenManager.PEN_START)
            Device.currentDevice().setBrushRawDrawingEnabled(true)
            Device.currentDevice().setEraserRawDrawingEnabled(true, StrokeStyle.SOFT_ERASER)
            reader.setSingleRegionMode()
            configure(state)
            reader.resume()
            EpdController.setScreenHandWritingPenState(view, EpdPenManager.PEN_DRAWING)
            check(EpdController.getPenState() == EpdPenManager.PEN_DRAWING)
        }.onFailure { failed(view, it) }
    }

    private fun configure(state: InkState, previous: InkState? = null) {
        fun pixels(rect: RectF): Rect {
            val scale = state.scale
            return Rect(
                (rect.left * scale).toInt(),
                (rect.top * scale).toInt(),
                (rect.right * scale).toInt(),
                (rect.bottom * scale).toInt()
            )
        }
        if (previous?.scale != state.scale || previous.areas != state.areas) {
            reader.setLimitRect(pixels(state.areas.single()))
        }
        if (previous?.scale != state.scale || previous.holes != state.holes) {
            reader.setExcludeRect(state.holes.map(::pixels))
        }
        val changedTool = previous?.tool != state.tool
        if (changedTool) EpdController.setStrokeStyle(checkNotNull(state.tool.panelStyle))
        if (changedTool || previous.color != state.color) {
            // BOOX applies its own marker blend. A translucent input can leave the panel blank.
            val color = if (state.tool == InkTool.MARKER) state.color or Color.BLACK else state.color
            EpdController.setStrokeColor(color)
            reader.setStrokeColor(color)
        }
        if (changedTool || previous.pixels != state.pixels) reader.setStrokeWidth(state.pixels)
    }

    private fun release(quit: Boolean) {
        ink = null
        main.removeCallbacks(arming)
        view.removeCallbacks(arming)
        if (started) {
            runCatching { EpdController.enablePost(1) }
                .onFailure { Log.w(TAG, "BOOX could not restore screen updates.", it) }
            runCatching { EpdController.setScreenHandWritingPenState(view, EpdPenManager.PEN_PAUSE) }
                .onFailure { Log.w(TAG, "BOOX could not pause handwriting.", it) }
            runCatching { Device.currentDevice().setEraserRawDrawingEnabled(false, StrokeStyle.DASH) }
                .onFailure { Log.w(TAG, "BOOX could not restore its eraser.", it) }
        }
        runCatching { reader.pause() }.onFailure { Log.w(TAG, "BOOX could not pause the pen reader.", it) }
        if (quit) {
            runCatching { reader.quit() }.onFailure { Log.w(TAG, "BOOX could not close the pen reader.", it) }
        }
        if (started) {
            // On Note Air6 C, PAUSE still reports a valid pen state. Fully release the panel over menus.
            runCatching { EpdController.setScreenHandWritingPenState(view, EpdPenManager.PEN_STOP) }
                .onFailure { Log.w(TAG, "BOOX could not stop handwriting.", it) }
            started = false
        }
        // Finish an already lifted stroke before the notebook hides or changes hands.
        synchronized(this) {
            main.removeCallbacks(deliver)
            deliver.run()
            contact = null
        }
        dirty.setEmpty()
    }

    private fun post(action: () -> Unit) {
        pending.add { if (current === this) action() }
        main.post(deliver)
    }

    @Synchronized
    private fun begin(point: TouchPoint) {
        val state = ink ?: return
        contact = state
        val x = point.x
        val y = point.y
        post { view.panelDown(state, x, y) }
    }

    @Synchronized
    private fun finish(list: TouchPointList, erasing: Boolean) {
        val state = contact ?: return
        val lifted = SystemClock.uptimeMillis()
        val erase = erasing || state.tool == InkTool.ERASER
        // The SDK detaches this list on lift, so encoding need not block the next contact.
        post {
            val fountain = !erase && state.tool == InkTool.PEN
            val stroke = BooxStroke(list.points, state.scale, if (fountain) pressure else null)
            val pad = ceil(state.pixels).toInt() + 2
            if (!stroke.bounds.isEmpty) stroke.bounds.inset(-pad, -pad)
            if (!erase && state.tool == InkTool.MARKER) dirty.union(stroke.bounds)
            view.panelUp(stroke, erase, lifted)
        }
        contact = null
    }

    override fun onBeginRawDrawing(active: Boolean, point: TouchPoint) = begin(point)

    override fun onRawDrawingTouchPointMoveReceived(point: TouchPoint) = Unit

    override fun onRawDrawingTouchPointListReceived(points: TouchPointList) = finish(points, false)

    override fun onEndRawDrawing(active: Boolean, point: TouchPoint) = Unit

    override fun onBeginRawErasing(active: Boolean, point: TouchPoint) = begin(point)

    override fun onRawErasingTouchPointMoveReceived(point: TouchPoint) = Unit

    override fun onRawErasingTouchPointListReceived(points: TouchPointList) = finish(points, true)

    override fun onEndRawErasing(active: Boolean, point: TouchPoint) = Unit

    companion object {
        private const val OPEN_MILLIS = 500L
        private const val TAG = "Kodosi"

        // The panel and reader are shared by all windows on the device.
        private var current: BooxPen? = null
        private var broken = false

        fun quickInk(surface: View) {
            runCatching { EpdController.setViewDefaultUpdateMode(surface, UpdateMode.DU) }
                .onFailure { Log.w(TAG, "BOOX could not change how the wet ink shows.", it) }
        }

        fun update(view: InkLayer, state: InkState?): Boolean {
            if (broken) return false
            val ink = state?.takeIf { it.areas.size == 1 && it.tool.panelStyle != null }
            val previous = current
            if (previous != null && previous.view !== view) return false
            // The SDK ignores an empty exclusion list instead of clearing old holes.
            if (previous?.ink?.holes?.isNotEmpty() == true && ink?.holes.isNullOrEmpty()) stop(view)
            if (ink == null && current == null) return false
            return runCatching {
                // start() opens the reader without reporting input. Only arm() gives it the stylus.
                val pen = current ?: BooxPen(view).also {
                    current = it
                    it.open()
                }
                val old = pen.ink
                if (ink == null) {
                    if (old != null) pen.release(quit = false)
                    return@runCatching false
                }
                if (old !== ink && pen.started) pen.configure(ink, old)
                pen.ink = ink
                if (old == null) pen.arm()
                true
            }.onFailure { failed(view, it) }.getOrDefault(false)
        }

        fun repair(view: InkLayer, sweep: Rect, box: RectF?) {
            val pen = current?.takeIf { it.view === view } ?: return
            val scale = pen.ink?.scale ?: return
            pen.dirty.union(sweep)
            if (box == null) return
            pen.dirty.union(
                (box.left * scale).toInt() - 2,
                (box.top * scale).toInt() - 2,
                ceil(box.right * scale).toInt() + 2,
                ceil(box.bottom * scale).toInt() + 2
            )
        }

        fun needsRepaint(view: InkLayer) = current?.let { it.view === view && !it.dirty.isEmpty } == true

        fun repaint(view: InkLayer) {
            val pen = current?.takeIf { it.view === view && it.contact == null } ?: return
            val dirty = pen.dirty
            if (dirty.isEmpty) return
            runCatching {
                EpdController.enablePost(1)
                if (dirty.intersect(0, 0, view.width, view.height)) {
                    EpdController.handwritingRepaint(view, dirty.left, dirty.top, dirty.right, dirty.bottom)
                }
                dirty.setEmpty()
            }.onFailure { failed(view, it) }
        }

        fun stop(view: InkLayer) {
            val pen = current?.takeIf { it.view === view } ?: return
            pen.release(quit = true)
            current = null
        }

        private fun failed(view: InkLayer, problem: Throwable) {
            Log.w(TAG, "BOOX handwriting unavailable; using Android ink.", problem)
            broken = true
            stop(view)
            view.inked()
            view.invalidate()
        }
    }
}
