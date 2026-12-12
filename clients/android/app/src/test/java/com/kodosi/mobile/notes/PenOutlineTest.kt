package com.kodosi.mobile.notes

import org.junit.Assert.assertEquals
import org.junit.Test

class PenOutlineTest {
    private class Trace : OutlineSink {
        val commands = mutableListOf<List<Double>>()

        override fun moveTo(x: Double, y: Double) {
            commands += listOf(x, y)
        }
        override fun quadTo(x1: Double, y1: Double, x: Double, y: Double) {
            commands += listOf(x1, y1, x, y)
        }
        override fun lineTo(x: Double, y: Double) {
            commands += listOf(x, y)
        }
        override fun arcTo(radius: Double, x: Double, y: Double) {
            commands += listOf(radius, x, y)
        }
        override fun dot(x: Double, y: Double, radius: Double) {
            commands += listOf(x, y, radius)
        }
        override fun close() {
            commands.add(emptyList())
        }
    }

    @Test
    fun predictionsAreReplacedAndShorterStrokesCanReuseTheRenderer() {
        val outline = PenOutline()
        val points = List(139) { PenPoint(it.toDouble(), (it % 8).toDouble(), (it % 17) / 16.0) }
        for (size in listOf(139, 1, 2, 15, 34)) {
            var confirmed = 0
            for (count in 1..size) {
                val predicted = if (count % 2 == 0) points.takeLast(3) else emptyList()
                val shown = points.take(count) + predicted
                val actual = Trace()
                val expected = Trace()
                outline.draw(shown, 3.0, actual, confirmed)
                PenOutline().draw(shown, 3.0, expected)
                assertEquals(expected.commands, actual.commands)
                confirmed = count
            }
            val actual = Trace()
            val expected = Trace()
            outline.draw(points.take(size), 3.0, actual, size)
            PenOutline().draw(points.take(size), 3.0, expected)
            assertEquals(expected.commands, actual.commands)
        }
    }
}
