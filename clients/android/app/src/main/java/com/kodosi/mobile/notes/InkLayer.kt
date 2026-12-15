package com.kodosi.mobile.notes

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.Rect
import android.graphics.RectF
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.view.MotionEvent
import android.view.SurfaceView
import android.view.View
import android.view.ViewGroup
import android.webkit.WebView
import android.widget.FrameLayout
import androidx.core.view.descendants
import androidx.ink.authoring.ExperimentalCustomShapeWorkflowApi
import androidx.ink.authoring.InProgressShapesCompletedListener
import androidx.ink.authoring.InProgressShapesView
import androidx.ink.authoring.InProgressStrokeId
import androidx.input.motionprediction.MotionEventPredictor

@SuppressLint("ViewConstructor")
@OptIn(ExperimentalCustomShapeWorkflowApi::class)
internal class InkLayer(context: Context, private val web: WebView, private val page: NotesPage) :
    FrameLayout(context) {
    private sealed interface Gesture

    private data object Web : Gesture

    private data object Dropped : Gesture

    private class Pen(val shape: InProgressStrokeId, val samples: PenSamples, var unbuffered: Boolean) : Gesture

    private var shapes: InProgressShapesView<PenSpec, PenShape, PenStroke>? = null
    private var predictor: PenPrediction? = null
    private var gesture: Gesture? = null
    private var panelContact = false
    private var panelEndedAt = Long.MIN_VALUE
    private var hovering = false
    private var penSeenAt = Long.MIN_VALUE / 2
    private val main = Handler(Looper.getMainLooper())

    private val wet = HashMap<Int, InProgressStrokeId>()

    private var sent = 0
    private var dried = 0

    private var quickSurface: SurfaceView? = null

    private val repaint = Runnable { BooxPen.repaint(this) }
    private val timeout = Runnable { dry(sent) }
    private val ready = object : WebView.VisualStateCallback() {
        override fun onComplete(requestId: Long) {
            val number = requestId.toInt()
            if (number <= dried || !web.isAttachedToWindow || page.layer !== this@InkLayer) return
            // WebView guarantees the new DOM in the next draw, not the frame already on screen.
            if (web.isHardwareAccelerated) {
                web.viewTreeObserver.registerFrameCommitCallback { dry(number) }
            } else {
                web.postOnAnimation { dry(number) }
            }
            web.invalidate()
        }
    }

    val drawingWithAndroid: Boolean get() = gesture is Pen
    private val handwriting: Boolean get() = page.paper || page.onyx
    private val active: Boolean get() = page.shown && isShown && windowVisibility == VISIBLE && hasWindowFocus()

    init {
        (web.parent as? ViewGroup)?.removeView(web)
        // The keyboard's handwriting region can overlap the ink above and below an editable line.
        if (page.onyx) web.isAutoHandwritingEnabled = false
        addView(web, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT))
    }

    override fun onAttachedToWindow() {
        super.onAttachedToWindow()
        page.layer = this
        updatePrediction()
        inked()
    }

    override fun onDetachedFromWindow() {
        interrupt()
        predictor = null
        main.removeCallbacksAndMessages(null)
        if (page.layer === this) page.layer = null
        gesture = null
        shapes?.removeCompletedShapes(wet.values.toSet())
        wet.clear()
        dried = sent
        super.onDetachedFromWindow()
    }

    override fun dispatchGenericMotionEvent(event: MotionEvent): Boolean {
        if (pencil(event, 0)) {
            when (event.actionMasked) {
                MotionEvent.ACTION_HOVER_ENTER, MotionEvent.ACTION_HOVER_MOVE -> hovering = true
                MotionEvent.ACTION_HOVER_EXIT -> hovering = false
            }
            penSeenAt = event.eventTime
            if (page.ink?.androidInk == true && !handwriting) shapes()
        }
        return super.dispatchGenericMotionEvent(event)
    }

    override fun onWindowFocusChanged(hasWindowFocus: Boolean) {
        super.onWindowFocusChanged(hasWindowFocus)
        if (hasWindowFocus) inked() else interrupt()
    }

    override fun onVisibilityAggregated(isVisible: Boolean) {
        super.onVisibilityAggregated(isVisible)
        if (isVisible) inked() else interrupt()
    }

    override fun onSizeChanged(w: Int, h: Int, oldw: Int, oldh: Int) {
        super.onSizeChanged(w, h, oldw, oldh)
        if (oldw > 0 && oldh > 0) interrupt()
    }

    fun updatePrediction() {
        // Predicted strokes can leave ghosts on e-paper.
        predictor = if (shapes == null || handwriting) {
            null
        } else {
            PenPrediction { MotionEventPredictor.newInstance(this) }
        }
    }

    private fun interrupt() {
        hovering = false
        penSeenAt = Long.MIN_VALUE / 2
        if (page.onyx) BooxPen.stop(this)
        cancelPanel()
        cancelPen()
        if (gesture == Web) page.penCancel()
    }

    private fun cancelPanel() {
        if (panelContact) {
            panelContact = false
            page.penCancel()
        }
        main.removeCallbacks(repaint)
    }

    private fun cancelPen() {
        val pen = gesture as? Pen ?: return
        gesture = Dropped
        predictor?.cancel()
        shapes?.cancelShape(pen.shape)
        page.penCancel()
    }

    fun inked() {
        if (!active) {
            interrupt()
            return
        }
        val ink = page.ink
        if (ink?.androidInk != true) cancelPen()
        if (page.onyx && BooxPen.update(this, ink)) return
        cancelPanel()
        if (ink == null) hovering = false
        if (handwriting && ink?.androidInk == true) shapes()
    }

    fun panelDown(ink: InkState, x: Float, y: Float) {
        if (gesture is Pen || !within(ink, x, y)) return
        if (panelContact) page.penCancel()
        panelContact = true
        penSeenAt = SystemClock.uptimeMillis()
        main.removeCallbacks(repaint)
        page.penDown(x / ink.scale, y / ink.scale)
    }

    fun panelUp(stroke: BooxStroke, erasing: Boolean, lifted: Long) {
        if (!panelContact) return
        panelContact = false
        panelEndedAt = lifted
        penSeenAt = panelEndedAt
        commit(page.nextStroke(), stroke.samples, straight = false, erasing, stroke.bounds)
    }

    private fun commit(number: Int, flat: String, straight: Boolean, erasing: Boolean, panel: Rect? = null) {
        sent = number
        page.penUp(number, flat, straight, erasing, panel)
        main.removeCallbacks(timeout)
        main.postDelayed(timeout, DRY_MILLIS)
    }

    override fun dispatchTouchEvent(event: MotionEvent): Boolean {
        val index = event.actionIndex
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                // Android can start a new gesture without delivering the previous up.
                cancelPen()
                gesture = when {
                    !active && pencil(event, 0) -> Dropped
                    panelContact || (pencil(event, 0) && event.eventTime <= panelEndedAt) -> Dropped
                    takes(event, 0) -> start(event, 0)
                    event.getToolType(0) == MotionEvent.TOOL_TYPE_FINGER && palm(event) -> Dropped
                    else -> Web
                }
            }

            MotionEvent.ACTION_POINTER_DOWN -> if (
                gesture !is Pen && !panelContact && event.eventTime > panelEndedAt && takes(event, index)
            ) {
                if (gesture == Web) {
                    val cancel = MotionEvent.obtain(event).apply { action = MotionEvent.ACTION_CANCEL }
                    super.dispatchTouchEvent(cancel)
                    cancel.recycle()
                }
                gesture = start(event, index)
            }
        }
        if ((0 until event.pointerCount).any { pencil(event, it) }) penSeenAt = event.eventTime
        val handled = when (val now = gesture) {
            is Pen -> follow(event, now)
            Dropped -> true
            Web, null -> super.dispatchTouchEvent(event)
        }
        if (event.actionMasked == MotionEvent.ACTION_UP || event.actionMasked == MotionEvent.ACTION_CANCEL) {
            gesture = null
        }
        return handled
    }

    fun applied(number: Int, panel: Rect?, kept: Boolean, erased: RectF?) {
        if (number <= dried || number > sent || !web.isAttachedToWindow) return
        if (panel != null) {
            if (!kept) {
                BooxPen.repair(this, panel, erased)
            } else if (number == dried + 1 && !BooxPen.needsRepaint(this)) {
                // The panel already shows this stroke. Don't replace it with a WebView frame on lift.
                dry(number)
                return
            }
        }
        web.postVisualStateCallback(number.toLong(), ready)
    }

    private fun dry(number: Int) {
        if (number <= dried || number > sent) return
        dried = number
        if (wet.isNotEmpty()) {
            val gone = wet.filterKeys { it <= number }
            gone.keys.forEach(wet::remove)
            if (gone.isNotEmpty()) shapes?.removeCompletedShapes(gone.values.toSet())
        }
        if (dried != sent) return
        main.removeCallbacks(timeout)
        if (!page.onyx || panelContact || !BooxPen.needsRepaint(this)) return
        if (page.ink?.tool == InkTool.MARKER) {
            main.post(repaint)
        } else {
            main.postAtTime(repaint, panelEndedAt + REPAINT_MILLIS)
        }
    }

    private fun pencil(event: MotionEvent, index: Int) = event.getToolType(index).let {
        it == MotionEvent.TOOL_TYPE_STYLUS || it == MotionEvent.TOOL_TYPE_ERASER
    }

    private fun palm(event: MotionEvent): Boolean {
        if (!hovering && event.eventTime - penSeenAt >= PALM_MILLIS) return false
        val ink = page.ink ?: return false
        return ink.areas.any { it.contains(event.x / ink.scale, event.y / ink.scale) }
    }

    private fun takes(event: MotionEvent, index: Int): Boolean {
        if (!active) return false
        val ink = page.ink ?: return false
        if (!ink.androidInk) return false
        if (event.getToolType(index) != MotionEvent.TOOL_TYPE_STYLUS || event.buttonState and ERASES != 0) return false
        return within(ink, event.getX(index), event.getY(index))
    }

    private fun within(ink: InkState, x: Float, y: Float): Boolean {
        val left = x / ink.scale
        val top = y / ink.scale
        return ink.areas.any { it.contains(left, top) } && ink.holes.none { it.contains(left, top) }
    }

    private fun start(event: MotionEvent, index: Int): Pen {
        val ink = checkNotNull(page.ink)
        val view = shapes()
        requestUnbufferedDispatch(event)
        val unit = ink.unit * ink.scale.toDouble()
        val spec = PenSpec(
            page.nextStroke(),
            ink.color,
            ink.width * unit,
            unit,
            ink.scale,
            ink.tool,
            handwriting
        )
        val pointer = event.getPointerId(index)
        val shape = view.startShape(event, pointer, spec)
        quickInk(view)
        val samples = PenSamples(spec, pointer)
        samples.record(event)
        page.penDown(event.getX(index) / ink.scale, event.getY(index) / ink.scale)
        // requestUnbufferedDispatch takes effect only on a gesture's first touch or on a move.
        return Pen(shape, samples, unbuffered = event.actionMasked == MotionEvent.ACTION_DOWN)
    }

    private fun follow(event: MotionEvent, pen: Pen): Boolean {
        val view = shapes ?: return true
        val ahead = if (pen.samples.spec.tool == InkTool.LINE) null else predictor?.record(event)
        when (event.actionMasked) {
            MotionEvent.ACTION_MOVE -> {
                if (!pen.unbuffered) {
                    requestUnbufferedDispatch(event)
                    pen.unbuffered = true
                }
                try {
                    if (pen.samples.record(event)) {
                        view.addToShape(event, pen.samples.pointer, pen.shape, ahead)
                    } else {
                        cancelPen()
                    }
                } finally {
                    ahead?.recycle()
                }
            }

            MotionEvent.ACTION_UP, MotionEvent.ACTION_POINTER_UP -> {
                if (event.getPointerId(event.actionIndex) != pen.samples.pointer) {
                    if (event.actionMasked == MotionEvent.ACTION_UP) cancelPen()
                    return true
                }
                if (event.flags and MotionEvent.FLAG_CANCELED != 0) {
                    view.cancelShape(pen.shape, event)
                    page.penCancel()
                } else {
                    val samples = pen.samples
                    samples.record(event)
                    view.finishShape(event, samples.pointer, pen.shape)
                    samples.finish { number, points, straight, scale ->
                        commit(number, strokeSamples(points, scale), straight, erasing = false)
                    }
                }
                gesture = Dropped
            }

            MotionEvent.ACTION_CANCEL -> {
                view.cancelShape(pen.shape, event)
                page.penCancel()
            }
        }
        return true
    }

    private fun quickInk(view: InProgressShapesView<*, *, *>) {
        if (!page.onyx || quickSurface?.isAttachedToWindow == true) return
        val surface = view.descendants.filterIsInstance<SurfaceView>().firstOrNull() ?: return
        if (surface === quickSurface) return
        BooxPen.quickInk(surface)
        quickSurface = surface
    }

    private fun shapes() = shapes ?: InProgressShapesView<PenSpec, PenShape, PenStroke>(context).also { view ->
        view.customShapeWorkflow = PenWorkflow()
        view.importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
        view.addCompletedShapesListener(
            object : InProgressShapesCompletedListener<PenStroke> {
                override fun onShapesCompleted(shapes: Map<InProgressStrokeId, PenStroke>) = finished(shapes)
            }
        )
        addView(view, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT))
        view.eagerInit()
        if (page.paper) quickInk(view)
        shapes = view
        updatePrediction()
    }

    private fun finished(done: Map<InProgressStrokeId, PenStroke>) {
        val (dry, waiting) = done.entries.partition { it.value.spec.number <= dried }
        if (dry.isNotEmpty()) shapes?.removeCompletedShapes(dry.map { it.key }.toSet())
        for ((shape, stroke) in waiting) wet[stroke.spec.number] = shape
    }

    private companion object {
        const val PALM_MILLIS = 500L
        const val DRY_MILLIS = 3_000L

        const val REPAINT_MILLIS = 120L
        const val ERASES = MotionEvent.BUTTON_STYLUS_PRIMARY or MotionEvent.BUTTON_SECONDARY
    }
}
