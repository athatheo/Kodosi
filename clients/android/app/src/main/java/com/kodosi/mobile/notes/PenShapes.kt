package com.kodosi.mobile.notes

import android.graphics.Canvas
import android.graphics.Matrix
import android.graphics.Paint
import android.graphics.Path
import android.graphics.RectF
import androidx.core.graphics.withMatrix
import androidx.ink.authoring.CompletedShapeRenderer
import androidx.ink.authoring.ExperimentalCustomShapeWorkflowApi
import androidx.ink.authoring.InProgressShape
import androidx.ink.authoring.InProgressShapeRenderer
import androidx.ink.authoring.ShapeWorkflow
import androidx.ink.geometry.Box
import androidx.ink.geometry.MutableBox
import androidx.ink.strokes.StrokeInput
import androidx.ink.strokes.StrokeInputBatch
import kotlin.math.atan2
import kotlin.math.hypot
import kotlin.math.max
import kotlin.math.sqrt

/**
 * What a stroke is drawn with here: its [color], its [width] and the size of a drawing's [unit] in pixels of the
 * view, and the [scale] from CSS pixels of the page. [number] matches the page's word that it shows the stroke.
 * [completed] gets the stroke on the ink library's render thread as soon as it is complete, which is long before the
 * library hands it back.
 */
internal class PenSpec(
    val number: Int,
    val color: Int,
    val width: Double,
    val unit: Double,
    val scale: Float,
    val completed: (PenStroke) -> Unit
)

/** A finished stroke, in pixels of the view, drawn here until the page shows it. */
internal class PenStroke(val spec: PenSpec, val points: List<PenPoint>, val straight: Boolean, private val path: Path) {
    fun draw(canvas: Canvas, transform: Matrix, paint: Paint) = drawPath(canvas, transform, paint, path, spec.color)
}

private fun drawPath(canvas: Canvas, transform: Matrix, paint: Paint, path: Path, color: Int) {
    paint.color = color
    canvas.withMatrix(transform) { drawPath(path, paint) }
}

private fun inkPaint() = Paint(Paint.ANTI_ALIAS_FLAG).apply { style = Paint.Style.FILL }

/** How long the pencil rests at the end of a line before the line straightens, and how far it may wander meanwhile. */
private const val HOLD_MILLIS = 550L
private const val HOLD_STRAY = 3.0

/** The most that a stroke reaches beyond its points, as a share of its width: the page's widest pressure. */
private const val WIDEST = 0.5 * 1.55

/**
 * A stroke while the pencil draws it, shaped by the page's own outline. It runs on the ink library's render thread,
 * which redraws only the region that changed: the end of the stroke, which the next points reshape, and the
 * predicted points ahead of the pencil.
 */
@OptIn(ExperimentalCustomShapeWorkflowApi::class)
internal class PenShape : InProgressShape<PenSpec, PenStroke> {
    private var spec: PenSpec? = null
    private val real = ArrayList<PenPoint>()
    private val queued = ArrayList<PenPoint>()
    private val queuedTimes = ArrayList<Long>()
    private var queuedAhead: List<PenPoint>? = null
    private var ahead: List<PenPoint> = emptyList()
    private var line: List<PenPoint>? = null
    private var shown: List<PenPoint> = emptyList()
    private var resting: PenPoint? = null
    private var restingSince = 0L
    private var done = false
    private var canceled = false
    private var completed: PenStroke? = null
    private val dirty = RectF()
    private val region = MutableBox()
    private val input = StrokeInput()
    private val path = Path()

    override fun start(shapeSpec: PenSpec, systemElapsedTimeMillis: Long) {
        spec = shapeSpec
    }

    override fun enqueueInputs(realInputs: StrokeInputBatch, predictedInputs: StrokeInputBatch) {
        for (at in 0 until realInputs.size) {
            queued += read(realInputs, at)
            queuedTimes += input.elapsedTimeMillis
        }
        queuedAhead = List(predictedInputs.size) { read(predictedInputs, it) }
    }

    private fun read(batch: StrokeInputBatch, at: Int): PenPoint {
        batch.populate(at, input)
        val pressure = if (input.hasPressure) input.pressure.coerceIn(0f, 1f).toDouble() else 0.0
        return PenPoint(input.x.toDouble(), input.y.toDouble(), pressure)
    }

    // While the pencil rests, time alone can straighten the line.
    override fun changesWithTime() = !done && !canceled && line == null

    override fun update(shapeDurationMillis: Long) {
        val spec = spec ?: return
        val from = real.size
        queued.forEachIndexed { at, point ->
            real += point
            val rest = resting
            if (rest == null || hypot(point.x - rest.x, point.y - rest.y) > HOLD_STRAY * spec.unit) {
                resting = point
                restingSince = queuedTimes[at]
            }
        }
        val grew = queued.isNotEmpty()
        queued.clear()
        queuedTimes.clear()
        val predicted = queuedAhead?.also { ahead = it }
        queuedAhead = null
        var whole = shown.isEmpty()
        if (line == null && !done && real.size > 1 && shapeDurationMillis - restingSince >= HOLD_MILLIS) {
            line = straightened(real, spec.unit)?.also { whole = true }
        }
        if (!grew && predicted == null && !whole) return
        val next = line?.let { listOf(it[0], it[1].copy(x = real.last().x, y = real.last().y)) } ?: (real + ahead)
        val reach = spec.width * WIDEST + 2
        // A straightened line has two points, whatever the count of the points that the pencil drew.
        val start = if (whole || line != null) 0 else max(0, from - 4)
        include(shown, start, reach)
        include(next, start, reach)
        line = line?.let { next }
        shown = next
        path.rewind()
        outline(next, spec.width, PathOutline(path))
    }

    private fun include(points: List<PenPoint>, start: Int, reach: Double) {
        for (at in start until points.size) {
            val point = points[at]
            dirty.union(
                (point.x - reach).toFloat(),
                (point.y - reach).toFloat(),
                (point.x + reach).toFloat(),
                (point.y + reach).toFloat()
            )
        }
    }

    override fun cancel() {
        canceled = true
        val spec = spec ?: return
        include(shown, 0, spec.width * WIDEST + 2)
    }

    override fun getUpdatedRegion(): Box? =
        if (dirty.isEmpty) null else region.setXBounds(dirty.left, dirty.right).setYBounds(dirty.top, dirty.bottom)

    override fun resetUpdatedRegion() = dirty.setEmpty()

    override fun finishInput() {
        done = true
    }

    override fun forceCompletion() {
        if (completed == null) complete()
    }

    override fun getCompletedShape(): PenStroke? {
        if (completed == null && done) complete()
        return completed
    }

    private fun complete() {
        val spec = spec ?: return
        val points = line ?: real.toList()
        val finished = Path()
        outline(points, spec.width, PathOutline(finished))
        completed = PenStroke(spec, points, line != null, finished).also { if (!canceled) spec.completed(it) }
    }

    fun draw(canvas: Canvas, transform: Matrix, paint: Paint) {
        val spec = spec ?: return
        if (!canceled) drawPath(canvas, transform, paint, path, spec.color)
    }

    override fun prepareToRecycle() {
        spec = null
        real.clear()
        queued.clear()
        queuedTimes.clear()
        queuedAhead = null
        ahead = emptyList()
        line = null
        shown = emptyList()
        resting = null
        restingSince = 0L
        done = false
        canceled = false
        completed = null
        dirty.setEmpty()
        path.rewind()
    }
}

@OptIn(ExperimentalCustomShapeWorkflowApi::class)
internal class PenWorkflow : ShapeWorkflow<PenSpec, PenShape, PenStroke> {
    override fun getShapeType(shapeSpec: PenSpec) = 0

    override fun create(shapeType: Int) = PenShape()

    override val inProgressShapeRenderer = object : InProgressShapeRenderer<PenShape> {
        private val paint = inkPaint()

        override fun draw(canvas: Canvas, shape: PenShape, strokeToScreenTransform: Matrix) =
            shape.draw(canvas, strokeToScreenTransform, paint)
    }

    override val completedShapeRenderer = object : CompletedShapeRenderer<PenStroke> {
        private val paint = inkPaint()

        override fun draw(
            canvas: Canvas,
            shape: PenStroke,
            strokeToScreenTransform: Matrix,
            systemElapsedTimeMillis: Long
        ) = shape.draw(canvas, strokeToScreenTransform, paint)
    }
}

/** Writes an outline into a [Path], turning SVG's arcs into the arcs of a circle's bounds that a path takes. */
private class PathOutline(private val path: Path) : OutlineSink {
    private var x = 0.0
    private var y = 0.0
    private val oval = RectF()

    override fun moveTo(x: Double, y: Double) {
        path.moveTo(x.toFloat(), y.toFloat())
        at(x, y)
    }

    override fun quadTo(x1: Double, y1: Double, x: Double, y: Double) {
        path.quadTo(x1.toFloat(), y1.toFloat(), x.toFloat(), y.toFloat())
        at(x, y)
    }

    override fun lineTo(x: Double, y: Double) {
        path.lineTo(x.toFloat(), y.toFloat())
        at(x, y)
    }

    // SVG's arc from its two ends (https://www.w3.org/TR/SVG11/implnote.html#ArcConversionEndpointToCenter), for a
    // circle, without rotation, with large-arc 0 and sweep 1.
    override fun arcTo(radius: Double, x: Double, y: Double) {
        val hx = (this.x - x) / 2
        val hy = (this.y - y) / 2
        val squared = hx * hx + hy * hy
        if (squared == 0.0) return
        val r = max(radius, sqrt(squared))
        val reach = sqrt(max(0.0, (r * r - squared) / squared))
        val cx = reach * hy
        val cy = -reach * hx
        val start = atan2((hy - cy) / r, (hx - cx) / r)
        var sweep = Math.toDegrees(atan2((-hy - cy) / r, (-hx - cx) / r) - start)
        if (sweep < 0) sweep += 360
        val centerX = cx + (this.x + x) / 2
        val centerY = cy + (this.y + y) / 2
        oval.set((centerX - r).toFloat(), (centerY - r).toFloat(), (centerX + r).toFloat(), (centerY + r).toFloat())
        path.arcTo(oval, Math.toDegrees(start).toFloat(), sweep.toFloat(), false)
        at(x, y)
    }

    override fun dot(x: Double, y: Double, radius: Double) {
        path.addCircle(x.toFloat(), y.toFloat(), radius.toFloat(), Path.Direction.CW)
    }

    override fun close() = path.close()

    private fun at(x: Double, y: Double) {
        this.x = x
        this.y = y
    }
}
