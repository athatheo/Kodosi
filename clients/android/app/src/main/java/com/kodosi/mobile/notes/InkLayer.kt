package com.kodosi.mobile.notes

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.Rect
import android.graphics.RectF
import android.os.Handler
import android.os.Looper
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
import com.kodosi.mobile.reachOnyx

@SuppressLint("ViewConstructor")
@OptIn(ExperimentalCustomShapeWorkflowApi::class)
internal class InkLayer(context: Context, private val web: WebView, private val page: NotesPage) :
    FrameLayout(context) {
    private sealed interface Gesture

    private data object Web : Gesture

    private data object Dropped : Gesture

    private class Pen(val shape: InProgressStrokeId, val samples: PenSamples, var unbuffered: Boolean) : Gesture

    private var shapes: InProgressShapesView<PenSpec, PenShape, PenStroke>? = null
    private var predictor: MotionEventPredictor? = null
    private var gesture: Gesture? = null
    private var hovering = false
    private var penSeenAt = Long.MIN_VALUE / 2
    private val main = Handler(Looper.getMainLooper())

    private val wet = HashMap<Int, InProgressStrokeId>()

    private var sent = 0
    private var dried = 0

    private var quickSurface: SurfaceView? = null

    private var resting = false
    private val rest = Runnable { rest() }

    init {
        (web.parent as? ViewGroup)?.removeView(web)
        addView(web, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT))
    }

    override fun onAttachedToWindow() {
        super.onAttachedToWindow()
        page.layer = this
        updatePrediction()
    }

    override fun onDetachedFromWindow() {
        stopFastPen()
        hovering = false
        predictor = null
        main.removeCallbacksAndMessages(null)
        if (page.layer === this) page.layer = null
        cancelPen()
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
            val ink = page.ink
            if (ink != null) shapes()
            if (ink != null && hovering && within(ink, event.x, event.y)) {
                panelDraws(ink)
            } else if (BooxPen.drawsFor(this)) {
                removeCallbacks(rest)
                postDelayed(rest, LEAVE_MILLIS)
            }
        }
        return super.dispatchGenericMotionEvent(event)
    }

    override fun onWindowFocusChanged(hasWindowFocus: Boolean) {
        super.onWindowFocusChanged(hasWindowFocus)
        if (!hasWindowFocus) {
            hovering = false
            handBack()
        }
    }

    fun updatePrediction() {
        // Predicted strokes can leave ghosts on e-paper.
        predictor = if (shapes != null && !page.paper) MotionEventPredictor.newInstance(this) else null
    }

    fun stopFastPen() {
        removeCallbacks(rest)
        resting = false
        BooxPen.stop(this, web)
    }

    private fun cancelPen() {
        val pen = gesture as? Pen ?: return
        gesture = Dropped
        shapes?.cancelShape(pen.shape)
        page.penCancel()
    }

    fun inked() {
        val ink = page.ink
        if (ink == null) {
            cancelPen()
            hovering = false
            handBack()
        } else if (BooxPen.drawsFor(this)) {
            panelDraws(ink)
        }
    }

    override fun dispatchTouchEvent(event: MotionEvent): Boolean {
        val index = event.actionIndex
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> gesture = when {
                takes(event, 0) -> start(event, 0)
                event.getToolType(0) == MotionEvent.TOOL_TYPE_FINGER && palm(event) -> Dropped
                else -> Web
            }

            MotionEvent.ACTION_POINTER_DOWN -> if (gesture !is Pen && takes(event, index)) {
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

    fun dry(number: Int) {
        if (number <= dried || number > sent) return
        dried = number
        val gone = wet.filterKeys { it <= number }
        gone.keys.forEach(wet::remove)
        if (gone.isNotEmpty()) shapes?.removeCompletedShapes(gone.values.toSet())
        if (resting && dried >= sent) rest()
    }

    private fun panelDraws(ink: InkState) {
        removeCallbacks(rest)
        if (!page.booxFastPen || !BooxPen.available || !hasWindowFocus()) return
        val pixels = { area: RectF ->
            Rect(
                (area.left * ink.scale).toInt(),
                (area.top * ink.scale).toInt(),
                (area.right * ink.scale).toInt(),
                (area.bottom * ink.scale).toInt()
            )
        }
        val width = (ink.width * ink.unit * ink.scale).toFloat()
        if (BooxPen.draw(this, ink.areas.map(pixels), ink.holes.map(pixels), width, ink.color)) {
            postDelayed(rest, IDLE_MILLIS)
        } else {
            handBack()
        }
    }

    private fun rest() {
        removeCallbacks(rest)
        resting = dried < sent
        if (!resting) handBack()
    }

    private fun handBack() {
        removeCallbacks(rest)
        resting = false
        BooxPen.pause(this, web)
    }

    private fun pencil(event: MotionEvent, index: Int) = event.getToolType(index).let {
        it == MotionEvent.TOOL_TYPE_STYLUS || it == MotionEvent.TOOL_TYPE_ERASER
    }

    private fun palm(event: MotionEvent) = hovering || event.eventTime - penSeenAt < PALM_MILLIS

    private fun takes(event: MotionEvent, index: Int): Boolean {
        val ink = page.ink ?: return false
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
        val spec = PenSpec(page.nextStroke(), ink.color, ink.width * unit, unit, ink.scale)
        val pointer = event.getPointerId(index)
        val shape = view.startShape(event, pointer, spec)
        quickInk(view)
        panelDraws(ink)
        predictor?.record(event)
        val samples = PenSamples(spec, pointer)
        samples.record(event)
        page.penDown(event.getX(index) / ink.scale, event.getY(index) / ink.scale)
        // requestUnbufferedDispatch takes effect only on a gesture's first touch or on a move.
        return Pen(shape, samples, unbuffered = event.actionMasked == MotionEvent.ACTION_DOWN)
    }

    private fun follow(event: MotionEvent, pen: Pen): Boolean {
        val view = shapes ?: return true
        when (event.actionMasked) {
            MotionEvent.ACTION_MOVE -> {
                if (!pen.unbuffered) {
                    requestUnbufferedDispatch(event)
                    pen.unbuffered = true
                }
                if (BooxPen.drawsFor(this)) {
                    removeCallbacks(rest)
                    postDelayed(rest, IDLE_MILLIS)
                }
                pen.samples.record(event)
                predictor?.record(event)
                val ahead = predictor?.predict()
                view.addToShape(event, pen.samples.pointer, pen.shape, ahead)
                ahead?.recycle()
            }

            MotionEvent.ACTION_UP, MotionEvent.ACTION_POINTER_UP -> if (event.getPointerId(event.actionIndex) ==
                pen.samples.pointer
            ) {
                if (event.flags and MotionEvent.FLAG_CANCELED != 0) {
                    view.cancelShape(pen.shape, event)
                    page.penCancel()
                } else {
                    val samples = pen.samples
                    samples.record(event)
                    view.finishShape(event, samples.pointer, pen.shape)
                    val number = samples.spec.number
                    sent = number
                    samples.finish(page::penUp)
                    main.postDelayed({ dry(number) }, DRY_MILLIS)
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
        if (!reachOnyx()) return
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

        const val IDLE_MILLIS = 1_000L
        const val LEAVE_MILLIS = 200L
        const val ERASES = MotionEvent.BUTTON_STYLUS_PRIMARY or MotionEvent.BUTTON_SECONDARY
    }
}
