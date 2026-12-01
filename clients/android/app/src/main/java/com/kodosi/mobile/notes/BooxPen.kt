package com.kodosi.mobile.notes

import android.annotation.SuppressLint
import android.graphics.Rect
import android.os.SystemClock
import android.util.Log
import android.view.View
import com.kodosi.mobile.reachOnyx
import java.lang.ref.WeakReference
import java.lang.reflect.Method

/**
 * How a BOOX puts the pencil's ink on its panel. The app's own wet ink shows in BOOX's quick black-and-white update.
 * In BOOX's handwriting mode, the panel draws the pencil's strokes itself as the pencil moves, long before any app's
 * drawing could reach the panel, while the app's own updates wait. The app keeps getting the pencil as usual and
 * shows the real strokes once it hands the screen back.
 *
 * The calls are undocumented members of BOOX's framework, taken one for one from what BOOX's pen SDK does when the
 * firmware draws the ink: regions, then the pen states start and draw, and to hand back, posting on and the pause
 * state. Each call is guarded: the first failure hands the screen back to the app and turns the mode off until the
 * app restarts.
 */
internal object BooxPen {
    // The pen states, region modes, and pencil style of BOOX's pen SDK.
    private const val STOP = 0
    private const val START = 1
    private const val DRAWING = 2
    private const val PAUSE = 3
    private const val MULTI_REGION = 0
    private const val SINGLE_REGION = 1
    private const val PENCIL = 0

    /** How long the panel takes to show what the app posted, before the pencil may draw again (measured by Notable). */
    private const val SETTLE_MILLIS = 500L

    /** How long the app's next post keeps BOOX's update for repainting handwriting. */
    private const val REPAINT_MILLIS = 150L
    private const val TAG = "Kodosi"

    private class Calls(
        val penState: Method,
        val regionLimit: Method,
        val regionExclude: Method?,
        val regionMode: Method?,
        val strokeWidth: Method?,
        val strokeColor: Method?,
        val strokeStyle: Method?,
        val enablePost: Method?,
        val currentPenState: Method?
    )

    /** BOOX's update modes of a view, by the numbers that the firmware names. */
    private class Updates(val set: Method, val reset: Method, val quick: Int?, val repaint: Int?)

    private val calls: Calls? by lazy { bind() }
    private val updates: Updates? by lazy { bindUpdates() }

    // BOOX's own framework class, which only its devices have.
    @SuppressLint("PrivateApi")
    private fun helper(): Class<*> = Class.forName("android.onyx.ViewUpdateHelper")

    private fun bindUpdates(): Updates? {
        if (!reachOnyx()) return null
        return runCatching {
            val helper = helper()
            fun mode(name: String) = runCatching { helper.getField(name).getInt(null) }.getOrNull()
            Updates(
                set = View::class.java.getMethod("setDefaultUpdateMode", Int::class.javaPrimitiveType),
                reset = View::class.java.getMethod("resetUpdateMode"),
                quick = mode("UI_DU_MODE"),
                repaint = mode("HAND_WRITING_REPAINT_MODE")
            )
        }.onFailure { Log.w(TAG, "BOOX update modes are not available.", it) }.getOrNull()
    }

    private fun bind(): Calls? {
        if (!reachOnyx()) return null
        return runCatching {
            val helper = helper()
            val int = Int::class.javaPrimitiveType
            val float = Float::class.javaPrimitiveType
            val ints = IntArray::class.java
            fun find(owner: Class<*>, name: String, vararg types: Class<*>?) =
                runCatching { owner.getMethod(name, *types) }.getOrNull()
            fun need(name: String, vararg types: Class<*>?) = find(helper, name, *types) ?: error("$name is missing.")
            Calls(
                penState = need("setScreenHandWritingPenState", int),
                regionLimit = need("setScreenHandWritingRegionLimit", View::class.java, ints),
                regionExclude = find(helper, "setScreenHandWritingRegionExclude", View::class.java, ints),
                regionMode = find(helper, "setScreenHandWritingRegionMode", int),
                strokeWidth = find(helper, "setStrokeWidth", float),
                strokeColor = find(helper, "setStrokeColor", int),
                strokeStyle = find(helper, "setStrokeStyle", int),
                enablePost = find(helper, "enablePost", int),
                currentPenState = find(helper, "getPenState")
            )
        }.onFailure { Log.w(TAG, "BOOX handwriting mode is not available.", it) }.getOrNull()
    }

    private var broken = false
    private var host = WeakReference<View>(null)
    private var regions = IntArray(0)
    private var holes = IntArray(0)
    private var width = Float.NaN
    private var color = 0
    private var handedBackAt = 0L

    /** Whether the panel draws the pencil's strokes now. */
    var drawing = false
        private set

    val available: Boolean get() = calls != null && !broken

    /**
     * Shows the wet ink that the app draws on [surface] in BOOX's quick black-and-white update when [quick], which puts
     * it on the panel sooner, and else in the panel's usual update, which see-through ink like the marker's needs.
     */
    fun quickInk(surface: View, quick: Boolean) {
        val updates = updates ?: return
        val mode = updates.quick ?: return
        runCatching { if (quick) updates.set.invoke(surface, mode) else updates.reset.invoke(surface) }
            .onFailure { Log.w(TAG, "BOOX could not change how the wet ink shows.", it) }
    }

    /**
     * Lets the panel draw strokes [width] pixels wide in [color] within [regions] of [view], except for [holes]. The
     * rectangles are in the view's pixels. Returns whether the panel draws, which it does not while it settles.
     */
    fun draw(view: View, regions: List<Rect>, holes: List<Rect>, width: Float, color: Int): Boolean {
        val calls = calls?.takeUnless { broken } ?: return false
        if (!drawing && SystemClock.uptimeMillis() - handedBackAt < SETTLE_MILLIS) return false
        guard(view) {
            val limit = flat(regions)
            val exclude = flat(holes)
            if (!limit.contentEquals(this.regions)) {
                calls.regionMode?.invoke(null, if (regions.size > 1) MULTI_REGION else SINGLE_REGION)
                calls.regionLimit.invoke(null, view, limit)
                this.regions = limit
            }
            if (!exclude.contentEquals(this.holes)) {
                calls.regionExclude?.invoke(null, view, exclude)
                this.holes = exclude
            }
            if (width != this.width) calls.strokeWidth?.invoke(null, width)
            if (color != this.color) calls.strokeColor?.invoke(null, color)
            this.width = width
            this.color = color
            if (host.get() !== view) {
                calls.strokeStyle?.invoke(null, PENCIL)
                calls.penState.invoke(null, START)
                host = WeakReference(view)
            }
            if (!drawing) {
                calls.penState.invoke(null, DRAWING)
                drawing = true
                // A firmware that reads back another state may mean something else by it and leave the screen
                // frozen, so anything but the state asked for turns the mode off.
                val now = calls.currentPenState?.invoke(null) as? Int
                check(now == null || now == DRAWING)
            }
        }
        return drawing
    }

    /** Hands the screen back to the app, which shows [content] again with the update for repainting handwriting. */
    fun pause(view: View, content: View) {
        val calls = calls ?: return
        if (!drawing) return
        drawing = false
        handedBackAt = SystemClock.uptimeMillis()
        guard(view) {
            calls.enablePost?.invoke(null, 1)
            calls.penState.invoke(null, PAUSE)
            val updates = updates ?: return@guard
            val mode = updates.repaint ?: return@guard
            updates.set.invoke(content, mode)
            content.invalidate()
            content.postDelayed({ runCatching { updates.reset.invoke(content) } }, REPAINT_MILLIS)
        }
    }

    /** Ends the mode for [view], which is leaving the screen. */
    fun stop(view: View, content: View) {
        if (host.get() !== view) return
        pause(view, content)
        runCatching { calls?.penState?.invoke(null, STOP) }
        host.clear()
        regions = IntArray(0)
        holes = IntArray(0)
        width = Float.NaN
    }

    private fun flat(rects: List<Rect>) = IntArray(rects.size * 4).also { flat ->
        rects.forEachIndexed { at, rect ->
            flat[at * 4] = rect.left
            flat[at * 4 + 1] = rect.top
            flat[at * 4 + 2] = rect.right
            flat[at * 4 + 3] = rect.bottom
        }
    }

    private inline fun guard(view: View, call: () -> Unit) {
        runCatching(call).onFailure {
            Log.w(TAG, "BOOX handwriting mode stopped after a call that failed.", it)
            broken = true
            host.clear()
            if (drawing) {
                runCatching { calls?.enablePost?.invoke(null, 1) }
                runCatching { calls?.penState?.invoke(null, PAUSE) }
            }
            drawing = false
            view.invalidate()
        }
    }
}
