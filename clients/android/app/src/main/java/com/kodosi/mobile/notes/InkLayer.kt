package com.kodosi.mobile.notes

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.Rect
import android.graphics.RectF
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

/**
 * Hosts the notes page and draws the pencil's strokes over it while the pencil moves, which the web view would only
 * show frames later. The page says where the pencil draws and with what. Each finished stroke goes to the page, and
 * this layer stops drawing it once the page shows it. Fingers, and the pencil everywhere else, reach the page as
 * before, except that a palm resting while the pencil writes does not scroll the page.
 */
@SuppressLint("ViewConstructor")
@OptIn(ExperimentalCustomShapeWorkflowApi::class)
internal class InkLayer(context: Context, private val web: WebView, private val page: NotesPage) :
    FrameLayout(context) {
    private sealed interface Gesture

    private data object Web : Gesture

    /** A palm, or what is left on the screen after the pencil lifted, which the page never sees. */
    private data object Dropped : Gesture

    private class Pen(val pointer: Int, val shape: InProgressStrokeId) : Gesture

    private var shapes: InProgressShapesView<PenSpec, PenShape, PenStroke>? = null
    private var predictor: MotionEventPredictor? = null
    private var gesture: Gesture? = null
    private var hovering = false
    private var penSeenAt = Long.MIN_VALUE / 2
    private var count = 0

    /** The strokes that the page has but may not show yet, by their number, in the order they were drawn. */
    private val wet = LinkedHashMap<Int, InProgressStrokeId>()

    /** The surface of the wet ink on a BOOX, and whether it shows in the panel's quick update. */
    private var quickSurface: SurfaceView? = null
    private var quickShown = false

    /** Whether the panel hands the screen back as soon as the page shows the strokes that it has. */
    private var resting = false
    private val rest = Runnable { rest() }

    init {
        (web.parent as? ViewGroup)?.removeView(web)
        addView(web, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT))
    }

    override fun onAttachedToWindow() {
        super.onAttachedToWindow()
        page.layer = this
    }

    override fun onDetachedFromWindow() {
        removeCallbacks(rest)
        BooxPen.stop(this, web)
        if (page.layer === this) page.layer = null
        (gesture as? Pen)?.let {
            shapes?.cancelShape(it.shape)
            page.penCancel()
        }
        gesture = null
        shapes?.removeCompletedShapes(wet.values.toSet())
        wet.clear()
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
            // Setting up takes a moment, which the pencil's approach covers.
            if (ink != null) shapes()
            if (ink != null && hovering && within(ink, event.x, event.y)) {
                panelDraws(ink)
            } else if (BooxPen.drawing) {
                removeCallbacks(rest)
                postDelayed(rest, LEAVE_MILLIS)
            }
        }
        return super.dispatchGenericMotionEvent(event)
    }

    override fun onWindowFocusChanged(hasWindowFocus: Boolean) {
        super.onWindowFocusChanged(hasWindowFocus)
        // Whatever took the focus, such as a dialog, has to show at once.
        if (!hasWindowFocus) handBack()
    }

    /** The page changed where the pencil draws. */
    fun inked() {
        if (page.ink == null) handBack()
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
                // The page lets go of the fingers that came first, such as a palm put down before the pencil.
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

    /** The page shows the strokes up to [number] now, so this layer stops drawing them. */
    fun dry(number: Int) {
        val dried = wet.filterKeys { it <= number }
        if (dried.isEmpty()) return
        dried.keys.forEach(wet::remove)
        shapes?.removeCompletedShapes(dried.values.toSet())
        if (resting && wet.isEmpty()) rest()
    }

    /** On a BOOX with its fast pen on, lets the panel draw the pencil's strokes until the pencil rests or leaves. */
    private fun panelDraws(ink: InkState) {
        removeCallbacks(rest)
        // The panel draws in solid ink, which would hide the page under a marker's stroke.
        if (!page.booxFastPen || ink.color ushr 24 != 0xFF || !BooxPen.available) return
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
        }
    }

    /** Hands the screen back to the page once the page shows every stroke, so none of them blinks away. */
    private fun rest() {
        removeCallbacks(rest)
        resting = wet.isNotEmpty()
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

    // The eraser end and the barrel button erase, which the page does with the strokes it has.
    private fun takes(event: MotionEvent, index: Int): Boolean {
        val ink = page.ink ?: return false
        if (event.getToolType(index) != MotionEvent.TOOL_TYPE_STYLUS || event.buttonState and ERASES != 0) return false
        return within(ink, event.getX(index), event.getY(index))
    }

    private fun within(ink: InkState, x: Float, y: Float): Boolean {
        val (left, top) = x / ink.scale to y / ink.scale
        return ink.areas.any { it.contains(left, top) } && ink.holes.none { it.contains(left, top) }
    }

    private fun start(event: MotionEvent, index: Int): Pen {
        val ink = checkNotNull(page.ink)
        val view = shapes()
        requestUnbufferedDispatch(event)
        val unit = ink.unit * ink.scale.toDouble()
        val spec = PenSpec(++count, ink.color, ink.width * unit, unit, ink.scale)
        val pointer = event.getPointerId(index)
        val shape = view.startShape(event, pointer, spec)
        quickInk(view, ink)
        panelDraws(ink)
        predictor?.record(event)
        page.penDown(event.getX(index) / ink.scale, event.getY(index) / ink.scale)
        return Pen(pointer, shape)
    }

    private fun follow(event: MotionEvent, pen: Pen): Boolean {
        val view = shapes ?: return true
        when (event.actionMasked) {
            MotionEvent.ACTION_MOVE -> {
                if (BooxPen.drawing) {
                    removeCallbacks(rest)
                    postDelayed(rest, IDLE_MILLIS)
                }
                predictor?.record(event)
                val ahead = predictor?.predict()
                view.addToShape(event, pen.pointer, pen.shape, ahead)
                ahead?.recycle()
            }

            MotionEvent.ACTION_UP, MotionEvent.ACTION_POINTER_UP -> if (event.getPointerId(event.actionIndex) ==
                pen.pointer
            ) {
                // The system takes back a touch that it found to be accidental.
                if (event.flags and MotionEvent.FLAG_CANCELED != 0) {
                    view.cancelShape(pen.shape, event)
                    page.penCancel()
                } else {
                    view.finishShape(event, pen.pointer, pen.shape)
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

    /** On a BOOX, shows the wet ink in the panel's quick update, which the marker's see-through ink cannot use. */
    private fun quickInk(view: InProgressShapesView<*, *, *>, ink: InkState) {
        if (!reachOnyx()) return
        val quick = ink.color ushr 24 == 0xFF
        val surface = view.descendants.filterIsInstance<SurfaceView>().firstOrNull() ?: return
        if (surface === quickSurface && quick == quickShown) return
        BooxPen.quickInk(surface, quick)
        quickSurface = surface
        quickShown = quick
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
        // On e-paper a prediction that turns out wrong stays on the screen as a ghost.
        if (!page.paper) predictor = MotionEventPredictor.newInstance(this)
        shapes = view
    }

    private fun finished(done: Map<InProgressStrokeId, PenStroke>) {
        for ((shape, stroke) in done) {
            val number = stroke.spec.number
            if (wet.put(number, shape) != null) continue
            page.penUp(number, stroke.points, stroke.straight, stroke.spec.scale)
            // A page that never answers, as after it crashed, still lets the stroke go.
            postDelayed({ dry(number) }, DRY_MILLIS)
        }
    }

    private companion object {
        const val PALM_MILLIS = 500L
        const val DRY_MILLIS = 3_000L

        /** How long the pencil rests, or how long ago it left the drawings, before the panel hands the screen back. */
        const val IDLE_MILLIS = 1_000L
        const val LEAVE_MILLIS = 200L
        const val ERASES = MotionEvent.BUTTON_STYLUS_PRIMARY or MotionEvent.BUTTON_SECONDARY
    }
}
