package com.kodosi.mobile.notes

import kotlin.math.abs
import kotlin.math.hypot
import kotlin.math.max
import kotlin.math.min

// The stroke geometry of the notes page (notes/views/kit/src/ink.ts and shapes.ts), so that a stroke drawn here
// while the pencil moves looks like the page's own once the page takes it over.

/** Where the pencil was, and its pressure from 0 to 1, or 0 when the device reports none. */
internal data class PenPoint(val x: Double, val y: Double, val p: Double)

/** Receives a stroke's outline as the commands of an SVG path. */
internal interface OutlineSink {
    fun moveTo(x: Double, y: Double)
    fun quadTo(x1: Double, y1: Double, x: Double, y: Double)
    fun lineTo(x: Double, y: Double)

    /** SVG's `A radius radius 0 0 1 x y`: the shorter clockwise arc, widened to a half circle if it must be. */
    fun arcTo(radius: Double, x: Double, y: Double)

    /** The stroke of a single point. */
    fun dot(x: Double, y: Double, radius: Double)
    fun close()
}

/** A stroke's outline as a filled shape: wider under pressure and tapered at both ends. */
internal fun outline(points: List<PenPoint>, width: Double, sink: OutlineSink) {
    val first = points.firstOrNull() ?: return
    val half = width / 2
    if (points.size == 1) {
        sink.dot(first.x, first.y, half)
        sink.close()
        return
    }
    val last = points.size - 1
    val left = DoubleArray(points.size * 2)
    val right = DoubleArray(points.size * 2)
    points.forEachIndexed { at, point ->
        val before = points[max(0, at - 1)]
        val after = points[min(last, at + 1)]
        val length = hypot(after.x - before.x, after.y - before.y).takeIf { it != 0.0 } ?: 1.0
        val nx = -(after.y - before.y) / length
        val ny = (after.x - before.x) / length
        val pressed = if (point.p != 0.0) 0.45 + 1.1 * point.p else 1.0
        val end = min(1.0, 0.55 + 0.45 * min(at, last - at))
        val reach = half * pressed * end
        left[at * 2] = point.x + nx * reach
        left[at * 2 + 1] = point.y + ny * reach
        right[(last - at) * 2] = point.x - nx * reach
        right[(last - at) * 2 + 1] = point.y - ny * reach
    }
    val cap = rounded(half * 0.55)
    sink.moveTo(left[0], left[1])
    through(left, sink)
    sink.arcTo(cap, right[0], right[1])
    through(right, sink)
    sink.arcTo(cap, left[0], left[1])
    sink.close()
}

private fun through(side: DoubleArray, sink: OutlineSink) {
    val count = side.size / 2
    for (at in 1 until count) {
        val (x, y) = side[at * 2] to side[at * 2 + 1]
        if (at + 1 < count) {
            sink.quadTo(x, y, (x + side[at * 2 + 2]) / 2, (y + side[at * 2 + 3]) / 2)
        } else {
            sink.lineTo(x, y)
        }
    }
}

internal fun rounded(value: Double) = Math.round(value * 10) / 10.0

/** The shortest line that straightens, and how far it may stray from straight, in a drawing's units. */
private const val SHORTEST_LINE = 24.0
private const val LINE_STRAY = 0.08
private const val LEAST_STRAY = 6.0

/**
 * The stroke as a straight line from its first point to its last, when it already runs nearly straight, or null.
 * [unit] is the size of a drawing's unit in the points' own units. The line keeps the stroke's average pressure.
 */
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
