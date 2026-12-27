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

/** Lets the panel of a BOOX draw what the pen writes, faster than an app can, and gives each stroke to the page. */
internal class BooxPen private constructor(private val view: InkLayer) : RawInputCallback() {
    private val reader = RawInputReader()
    private val main = Handler.createAsync(Looper.getMainLooper())
    private val opening = SystemClock.uptimeMillis()
    private val arming = Runnable { arm() }
    private val resuming = Runnable { resume() }
    private val pressure = EpdController.getMaxTouchPressure().also { check(it.isFinite() && it > 0) }
    private val pending = ConcurrentLinkedQueue<() -> Unit>()
    private val deliver = Runnable { while (true) (pending.poll() ?: break).invoke() }
    private val dirty = Rect()

    @Volatile
    private var ink: InkState? = null

    @Volatile
    private var contact: InkState? = null
    private var started = false
    private var paused = false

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
            // DRAWING can take the stylus away from Android. Enter it only with a live reader.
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
            draw()
        }.onFailure { failed(view, it) }
    }

    private fun draw() {
        reader.resume()
        EpdController.setScreenHandWritingPenState(view, EpdPenManager.PEN_DRAWING)
        check(EpdController.getPenState() == EpdPenManager.PEN_DRAWING)
    }

    /**
     * The panel takes no other regions and no other pen while it draws, and does not show what changed on the page
     * without the pen. So it pauses, the page shows as it is now, and the pen goes on with the next frame.
     */
    private fun change(old: InkState, new: InkState) {
        val redrawn = old.panelArea != new.panelArea || old.panelHoles != new.panelHoles || old.paint != new.paint
        if (!redrawn && old.tool == new.tool && old.color == new.color && old.pixels == new.pixels) return
        view.removeCallbacks(resuming)
        if (!paused) {
            paused = true
            attempt("pause its pen reader") { reader.pause() }
            attempt("pause handwriting") { EpdController.setScreenHandWritingPenState(view, EpdPenManager.PEN_PAUSE) }
            attempt("restore screen updates") { EpdController.enablePost(1) }
        }
        configure(new, old)
        if (redrawn) {
            dirty.union(0, 0, view.width, view.height)
            view.invalidate()
            view.postOnAnimation(resuming)
        } else {
            resume()
        }
    }

    private fun resume() {
        if (current !== this || !paused) return
        if (!view.isShown || !view.hasWindowFocus()) return stop(view)
        runCatching {
            repaint()
            paused = false
            draw()
        }.onFailure { failed(view, it) }
    }

    private fun repaint() {
        if (dirty.isEmpty) return
        EpdController.enablePost(1)
        if (dirty.intersect(0, 0, view.width, view.height)) {
            EpdController.handwritingRepaint(view, dirty.left, dirty.top, dirty.right, dirty.bottom)
        }
        dirty.setEmpty()
    }

    private fun configure(state: InkState, previous: InkState? = null) {
        if (previous?.panelArea != state.panelArea) reader.setLimitRect(checkNotNull(state.panelArea))
        if (previous?.panelHoles != state.panelHoles) reader.setExcludeRect(state.panelHoles)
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

    private fun release() {
        ink = null
        main.removeCallbacks(arming)
        view.removeCallbacks(arming)
        view.removeCallbacks(resuming)
        attempt("pause its pen reader") { reader.pause() }
        attempt("close its pen reader") { reader.quit() }
        if (started) {
            attempt("restore its brush") { Device.currentDevice().setBrushRawDrawingEnabled(false) }
            attempt("restore its eraser") {
                Device.currentDevice().setEraserRawDrawingEnabled(false, StrokeStyle.DASH)
            }
            attempt("pause handwriting") { EpdController.setScreenHandWritingPenState(view, EpdPenManager.PEN_PAUSE) }
            // On Note Air6 C, PAUSE still reports a valid pen state. Fully release the panel over menus.
            attempt("stop handwriting") { EpdController.setScreenHandWritingPenState(view, EpdPenManager.PEN_STOP) }
            // Last, because PEN_STOP can leave the screen without updates.
            attempt("restore screen updates") { EpdController.enablePost(1) }
        }
        main.removeCallbacks(deliver)
        deliver.run()
        contact = null
        view.cancelPanel()
        dirty.setEmpty()
        view.invalidate()
    }

    private inline fun attempt(what: String, act: () -> Unit) {
        runCatching(act).onFailure { Log.w(TAG, "BOOX could not $what.", it) }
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
        contact = null
        val lifted = SystemClock.uptimeMillis()
        val erase = erasing || state.tool == InkTool.ERASER
        post {
            val fountain = !erase && state.tool == InkTool.PEN
            val stroke = BooxStroke(list.points, state.scale, if (fountain) pressure else null)
            val pad = ceil(if (erase) maxOf(state.eraserPixels, state.pixels) else state.pixels).toInt() + 2
            if (!stroke.bounds.isEmpty) stroke.bounds.inset(-pad, -pad)
            if (!erase && state.tool == InkTool.MARKER) dirty.union(stroke.bounds)
            view.panelUp(stroke, erase, lifted)
            if (ink != null) view.inked()
        }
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

        private var current: BooxPen? = null

        fun quickInk(surface: View) {
            runCatching { EpdController.setViewDefaultUpdateMode(surface, UpdateMode.DU) }
                .onFailure { Log.w(TAG, "BOOX could not change how the wet ink shows.", it) }
        }

        fun update(view: InkLayer, state: InkState?): Boolean {
            val ink = state?.takeIf { it.panelArea != null && it.tool.panelStyle != null }
            val previous = current
            if (previous != null && previous.view !== view) return false
            // Keep the regions for the whole stroke. The pen-up callback applies the latest page state.
            if (previous?.contact != null) return ink != null
            // A reader that is used again after PEN_STOP can leave a Note Air without a pen. The SDK ignores
            // an empty exclusion list instead of clearing old holes.
            if (ink == null || (previous?.ink?.panelHoles?.isNotEmpty() == true && ink.panelHoles.isEmpty())) {
                stop(view)
            }
            if (ink == null) return false
            return runCatching {
                val pen = current ?: BooxPen(view).also {
                    current = it
                    it.open()
                }
                val old = pen.ink
                pen.ink = ink
                if (old == null) {
                    pen.arm()
                } else if (pen.started) {
                    pen.change(old, ink)
                }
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
            val pen = current?.takeIf { it.view === view && it.contact == null && !it.paused } ?: return
            runCatching { pen.repaint() }.onFailure { failed(view, it) }
        }

        fun stop(view: InkLayer) {
            val pen = current?.takeIf { it.view === view } ?: return
            pen.release()
            current = null
        }

        private fun failed(view: InkLayer, problem: Throwable) {
            Log.w(TAG, "BOOX handwriting unavailable; using Android ink.", problem)
            stop(view)
            view.panelFailed()
        }
    }
}
