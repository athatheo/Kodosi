package com.kodosi.mobile.notes

import android.view.MotionEvent

internal fun List<PenPoint>.endingAt(last: PenPoint): List<PenPoint> =
    listOf(first(), this.last().copy(x = last.x, y = last.y))

internal fun MutableList<PenPoint>.setLineEnd(point: PenPoint) {
    if (size < 2) add(point) else this[1] = point
}

// Save on the input thread, in order with page switches and hide(). AndroidX
// Ink can finish rendering later or lose its surface when the sheet closes.
internal class PenSamples(val spec: PenSpec, val pointer: Int) {
    private val points = ArrayList<PenPoint>()

    fun record(event: MotionEvent): Boolean {
        val index = event.findPointerIndex(pointer)
        if (index < 0) return false
        if (spec.tool == InkTool.LINE) {
            add(event.getX(index), event.getY(index), 0f)
            return true
        }
        for (at in 0 until event.historySize) {
            add(
                event.getHistoricalX(index, at),
                event.getHistoricalY(index, at),
                event.getHistoricalPressure(index, at)
            )
        }
        add(event.getX(index), event.getY(index), event.getPressure(index))
        return true
    }

    private fun add(x: Float, y: Float, pressure: Float) {
        if (!x.isFinite() || !y.isFinite()) return
        val last = points.lastOrNull()
        if (last != null && last.x == x.toDouble() && last.y == y.toDouble()) return
        val point = PenPoint(x.toDouble(), y.toDouble(), spec.pressure(pressure))
        if (spec.tool == InkTool.LINE) points.setLineEnd(point) else points += point
    }

    fun finish(send: (Int, List<PenPoint>, Boolean, Float) -> Unit) {
        val line = spec.snapped
        val result = if (line != null && points.isNotEmpty()) line.endingAt(points.last()) else points
        send(spec.number, result, spec.tool == InkTool.LINE || line != null, spec.scale)
    }
}
