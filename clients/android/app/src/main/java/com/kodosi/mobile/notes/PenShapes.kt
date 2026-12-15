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
import kotlin.math.hypot
import kotlin.math.max

internal class PenSpec(
    val number: Int,
    val color: Int,
    val width: Double,
    val unit: Double,
    val scale: Float,
    val tool: InkTool,
    val handwriting: Boolean
) {
    fun pressure(value: Float): Double =
        if (tool == InkTool.PEN && value.isFinite()) value.coerceIn(0f, 1f).toDouble() else 0.0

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
    private val preview = Path()

    override fun start(shapeSpec: PenSpec, systemElapsedTimeMillis: Long) {
        spec = shapeSpec
    }

    override fun enqueueInputs(realInputs: StrokeInputBatch, predictedInputs: StrokeInputBatch) {
        if (spec?.tool == InkTool.LINE) {
            if (realInputs.size == 0) return
            if (real.isEmpty() && realInputs.size > 1) real += read(realInputs, 0)
            real.setLineEnd(read(realInputs, realInputs.size - 1))
            hasInputs = true
            return
        }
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
        val pressure = if (input.hasPressure) spec?.pressure(input.pressure) ?: 0.0 else 0.0
        return PenPoint(input.x.toDouble(), input.y.toDouble(), pressure)
    }

    override fun changesWithTime() = waitingForHold && !done && !canceled

    override fun update(shapeDurationMillis: Long) {
        val spec = spec ?: return
        val from = if (spec.tool == InkTool.LINE) 0 else real.size
        queued.forEachIndexed { at, point ->
            real += point
            val rest = resting
            if (rest == null || hypot(point.x - rest.x, point.y - rest.y) > HOLD_STRAY * spec.unit) {
                resting = point
                restingSince = queuedTimes[at]
            }
        }
        if (queued.isNotEmpty()) waitingForHold = !spec.handwriting && real.size > 1 && spec.snapped == null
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
        val start = max(0, fromPoint - 1)
        include(shown, start, reach)
        while (shown.size > fromPoint) shown.removeAt(shown.lastIndex)
        if (line != null) {
            shown.addAll(line.endingAt(real.last()))
            path.rewind()
            path.addInk(shown, spec.width)
        } else {
            for (at in from until real.size) shown += real[at]
            if (from == 0) path.rewind()
            path.addInk(real, spec.width, from)
            if (!done && predictions.isNotEmpty()) {
                shown.addAll(predictions)
                preview.set(path)
                preview.addInk(shown, spec.width, real.size)
            }
        }
        include(shown, start, reach)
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
        if (!canceled) drawPath(canvas, transform, paint, if (shown.size > real.size) preview else path, spec.color)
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
        preview.rewind()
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
