package com.kodosi.mobile.notes

import android.annotation.SuppressLint
import android.graphics.RectF
import android.os.SystemClock
import android.util.Log
import android.view.View
import com.kodosi.mobile.reachOnyx
import java.lang.ref.WeakReference
import java.lang.reflect.Method

internal object BooxPen {
    private const val STOP = 0
    private const val START = 1
    private const val DRAWING = 2
    private const val PAUSE = 3
    private const val MULTI_REGION = 0
    private const val SINGLE_REGION = 1
    private const val PENCIL = 0

    private const val SETTLE_MILLIS = 500L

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

    private class Updates(val set: Method, val reset: Method, val quick: Int?, val repaint: Int?)

    private val calls: Calls? by lazy { bind() }
    private val updates: Updates? by lazy { bindUpdates() }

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
    private var configured: InkState? = null
    private var regions = IntArray(0)
    private var holes = IntArray(0)
    private var width = Float.NaN
    private var color = 0
    private var handedBackAt = 0L

    private var drawing = false

    fun drawsFor(view: View): Boolean = drawing && host.get() === view

    val available: Boolean get() = calls != null && !broken

    fun quickInk(surface: View) {
        val updates = updates ?: return
        val mode = updates.quick ?: return
        runCatching { updates.set.invoke(surface, mode) }
            .onFailure { Log.w(TAG, "BOOX could not change how the wet ink shows.", it) }
    }

    fun draw(view: View, ink: InkState): Boolean {
        val calls = calls?.takeUnless { broken } ?: return false
        // Fast pen is panel-wide. A second window must not take over
        // while the first is drawing, or reuse the first window's regions.
        val previous = host.get()
        if (previous !== view) {
            if (drawing && previous != null) return false
            if (configured != null) release()
        }
        if (drawing && configured === ink) return true
        if (!drawing && SystemClock.uptimeMillis() - handedBackAt < SETTLE_MILLIS) return false
        if ((ink.holes.isNotEmpty() && calls.regionExclude == null) ||
            (ink.areas.size > 1 && calls.regionMode == null)
        ) {
            return false
        }
        guard(view) {
            val limit = flat(ink.areas, ink.scale)
            val exclude = flat(ink.holes, ink.scale)
            if (!limit.contentEquals(regions)) {
                calls.regionMode?.invoke(null, if (ink.areas.size > 1) MULTI_REGION else SINGLE_REGION)
                calls.regionLimit.invoke(null, view, limit)
                regions = limit
            }
            if (!exclude.contentEquals(holes)) {
                calls.regionExclude?.invoke(null, view, exclude)
                holes = exclude
            }
            val pixels = (ink.width * ink.unit * ink.scale).toFloat()
            if (pixels != width) calls.strokeWidth?.invoke(null, pixels)
            if (ink.color != color) calls.strokeColor?.invoke(null, ink.color)
            width = pixels
            color = ink.color
            configured = ink
            if (host.get() !== view) {
                calls.strokeStyle?.invoke(null, PENCIL)
                calls.penState.invoke(null, START)
                host = WeakReference(view)
            }
            if (!drawing) {
                calls.penState.invoke(null, DRAWING)
                drawing = true
                // Reading back another state suggests this firmware uses other values, which can freeze the screen.
                val now = calls.currentPenState?.invoke(null) as? Int
                check(now == null || now == DRAWING)
            }
        }
        return drawing
    }

    fun pause(view: View, content: View) {
        val calls = calls ?: return
        if (host.get() !== view || !drawing) return
        drawing = false
        handedBackAt = SystemClock.uptimeMillis()
        guard(view) {
            calls.enablePost?.invoke(null, 1)
            calls.penState.invoke(null, PAUSE)
            val updates = updates ?: return@guard
            val mode = updates.repaint ?: return@guard
            updates.set.invoke(content, mode)
            content.invalidate()
            content.postDelayed({
                runCatching { updates.reset.invoke(content) }
                    .onFailure { Log.w(TAG, "BOOX could not restore the display mode.", it) }
            }, REPAINT_MILLIS)
        }
    }

    fun stop(view: View, content: View) {
        if (host.get() !== view) return
        pause(view, content)
        release()
    }

    private fun release() {
        runCatching { calls?.penState?.invoke(null, STOP) }
            .onFailure { Log.w(TAG, "BOOX could not stop handwriting.", it) }
        drawing = false
        host.clear()
        configured = null
        regions = IntArray(0)
        holes = IntArray(0)
        width = Float.NaN
        color = 0
    }

    private fun flat(rects: List<RectF>, scale: Float) = IntArray(rects.size * 4).also { flat ->
        rects.forEachIndexed { at, rect ->
            flat[at * 4] = (rect.left * scale).toInt()
            flat[at * 4 + 1] = (rect.top * scale).toInt()
            flat[at * 4 + 2] = (rect.right * scale).toInt()
            flat[at * 4 + 3] = (rect.bottom * scale).toInt()
        }
    }

    private inline fun guard(view: View, call: () -> Unit) {
        runCatching(call).onFailure {
            Log.w(TAG, "BOOX handwriting mode stopped after a call that failed.", it)
            broken = true
            runCatching { calls?.enablePost?.invoke(null, 1) }
                .onFailure { Log.w(TAG, "BOOX could not restore screen updates.", it) }
            runCatching { calls?.penState?.invoke(null, PAUSE) }
                .onFailure { Log.w(TAG, "BOOX could not pause handwriting.", it) }
            release()
            view.invalidate()
        }
    }
}
