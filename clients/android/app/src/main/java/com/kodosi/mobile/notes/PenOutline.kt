package com.kodosi.mobile.notes

import android.graphics.Path
import kotlin.math.abs
import kotlin.math.hypot
import kotlin.math.max
import kotlin.math.roundToInt

// Mirrors the stroke geometry of notes/views/kit/src/ink.ts and shapes.ts so wet ink matches the page.

internal data class PenPoint(val x: Double, val y: Double, val p: Double)

internal fun strokeSamples(points: List<PenPoint>, scale: Float): String = buildString(points.size * 14) {
    for (point in points) appendSample(point.x, point.y, point.p, scale)
}

internal fun StringBuilder.appendSample(x: Double, y: Double, pressure: Double, scale: Float) {
    if (isNotEmpty()) append(',')
    append((x / scale * 100).roundToInt()).append(',')
    append((y / scale * 100).roundToInt()).append(',')
    append((pressure * 1000).roundToInt())
}

private fun PenPoint.radius(width: Double) = width * if (p == 0.0) 0.5 else 0.225 + 0.55 * p

internal fun Path.addInk(points: List<PenPoint>, width: Double, from: Int = 0) {
    for (at in from until points.size) {
        val point = points[at]
        val r = point.radius(width)
        addCircle(point.x.toFloat(), point.y.toFloat(), r.toFloat(), Path.Direction.CCW)
        if (at == 0) continue
        val start = points[at - 1]
        val dx = point.x - start.x
        val dy = point.y - start.y
        val length = hypot(dx, dy)
        if (length == 0.0) continue
        val nx = -dy / length
        val ny = dx / length
        val before = start.radius(width)
        moveTo((start.x + nx * before).toFloat(), (start.y + ny * before).toFloat())
        lineTo((point.x + nx * r).toFloat(), (point.y + ny * r).toFloat())
        lineTo((point.x - nx * r).toFloat(), (point.y - ny * r).toFloat())
        lineTo((start.x - nx * before).toFloat(), (start.y - ny * before).toFloat())
        close()
    }
}

private const val SHORTEST_LINE = 24.0
private const val LINE_STRAY = 0.08
private const val LEAST_STRAY = 6.0

internal fun straightened(points: List<PenPoint>, unit: Double): List<PenPoint>? {
    val first = points.firstOrNull() ?: return null
    val last = points.last()
    val chord = hypot(last.x - first.x, last.y - first.y)
    if (chord < SHORTEST_LINE * unit) return null
    val stray = max(LEAST_STRAY * unit, chord * LINE_STRAY)
    val dx = (last.x - first.x) / chord
    val dy = (last.y - first.y) / chord
    if (points.any { abs((it.x - first.x) * dy - (it.y - first.y) * dx) > stray }) return null
    val pressed = points.filter { it.p > 0 }
    val p = if (pressed.isEmpty()) 0.0 else pressed.sumOf { it.p } / pressed.size
    return listOf(PenPoint(first.x, first.y, p), PenPoint(last.x, last.y, p))
}
