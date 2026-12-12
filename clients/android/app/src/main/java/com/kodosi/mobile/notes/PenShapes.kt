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

internal class PenSpec(val number: Int, val color: Int, val width: Double, val unit: Double, val scale: Float) {
    // Only the renderer knows whether the hold gesture has visibly snapped.
    @Volatile
    var snapped: List<PenPoint>? = null
}

internal class PenStroke(val spec: PenSpec, private val path: Path) {
    fun draw(canvas: Canvas, transform: Matrix, paint: Paint) = drawPath(canvas, transform, paint, path, spec.color)
}

private fun drawPath(canvas: Canvas, transform: Matrix, paint: Paint, path: Path, color: Int) {
    paint.color = color
    canvas.withMatrix(transform) { drawPath(path, paint) }
}

private fun inkPaint() = Paint(Paint.ANTI_ALIAS_FLAG).apply { style = Paint.Style.FILL }

private const val HOLD_MILLIS = 550L
private const val HOLD_STRAY = 3.0

private const val WIDEST = 0.5 * 1.55

@OptIn(ExperimentalCustomShapeWorkflowApi::class)
internal class PenShape : InProgressShape<PenSpec, PenStroke> {
    private var spec: PenSpec? = null
    private val real = ArrayList<PenPoint>()
    private val queued = ArrayList<PenPoint>()
    private var queuedTimes = LongArray(8)
    private val predictions = ArrayList<PenPoint>()
    private var hasInputs = false
    private val shown = ArrayList<PenPoint>()
    private val outline = PenOutline()
    private var resting: PenPoint? = null
    private var restingSince = 0L
    private var waitingForHold = false
    private var done = false
    private var canceled = false
    private var completed: PenStroke? = null
    private val dirty = RectF()
    private val region = MutableBox()
    private val input = StrokeInput()
    private val path = Path()
    private val sink = PathOutline(path)

    override fun start(shapeSpec: PenSpec, systemElapsedTimeMillis: Long) {
        spec = shapeSpec
    }

    override fun enqueueInputs(realInputs: StrokeInputBatch, predictedInputs: StrokeInputBatch) {
        hasInputs = true
        val count = queued.size + realInputs.size
        if (count > queuedTimes.size) queuedTimes = queuedTimes.copyOf(max(count, queuedTimes.size * 2))
        for (at in 0 until realInputs.size) {
            queued += read(realInputs, at)
            queuedTimes[queued.lastIndex] = input.elapsedTimeMillis
        }
        predictions.clear()
        for (at in 0 until predictedInputs.size) predictions += read(predictedInputs, at)
    }

    private fun read(batch: StrokeInputBatch, at: Int): PenPoint {
        batch.populate(at, input)
        val pressure = if (input.hasPressure) input.pressure.coerceIn(0f, 1f).toDouble() else 0.0
        return PenPoint(input.x.toDouble(), input.y.toDouble(), pressure)
    }

    override fun changesWithTime() = waitingForHold && !done && !canceled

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
        if (queued.isNotEmpty()) waitingForHold = real.size > 1 && spec.snapped == null
        queued.clear()
        if (changesWithTime() && shapeDurationMillis - restingSince >= HOLD_MILLIS) {
            waitingForHold = false
            spec.snapped = straightened(real, spec.unit)
            if (spec.snapped == null && !hasInputs) return
        } else if (!hasInputs && !done) {
            return
        }
        val line = spec.snapped
        hasInputs = false

        // Invalidate both the last preview and its replacement. Keep the
        // unchanged prefix even when several batches arrived between draws.
        val fromPoint = if (line != null) 0 else from
        val reach = spec.width * WIDEST + 2
        val start = max(0, fromPoint - 4)
        include(shown, start, reach)
        while (shown.size > fromPoint) shown.removeAt(shown.lastIndex)
        if (line != null) {
            shown.addAll(line.endingAt(real.last()))
        } else {
            for (at in from until real.size) shown += real[at]
            if (!done) for (point in predictions) shown += point
        }
        include(shown, start, reach)
        path.rewind()
        outline.draw(shown, spec.width, sink, fromPoint)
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
        // Ink calls update after finishInput, so the final path already
        // excludes predictions. Its copy outlives this recycled renderer.
        completed = PenStroke(spec, Path(path))
    }

    fun draw(canvas: Canvas, transform: Matrix, paint: Paint) {
        val spec = spec ?: return
        if (!canceled) drawPath(canvas, transform, paint, path, spec.color)
    }

    override fun prepareToRecycle() {
        spec = null
        real.clear()
        queued.clear()
        predictions.clear()
        hasInputs = false
        shown.clear()
        resting = null
        restingSince = 0L
        waitingForHold = false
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
