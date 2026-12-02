package com.kodosi.mobile.notes

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class PenOutlineTest {
    // What the notes page's own outline() draws for the same points, which the wet ink matches to a tenth of a unit
    // until the page takes the stroke over.
    @Test
    fun strokesHaveThePagesOutline() {
        assertEquals("M1 5a4 4 0 1 0 8 0a4 4 0 1 0 -8 0Z", svg(8.0, PenPoint(5.0, 5.0, 0.0)))
        assertEquals(
            "M9.7 10.9Q22.2 16.8 28.9 16.7Q35.7 16.6 42.5 21.5Q49.3 26.4 54.5 34.2L59.7 42.1A1.4 1.4 0 0 1 61.1 41.3" +
                "Q52.7 23.6 45.5 16.7Q38.3 9.8 30.6 10.5Q22.8 11.2 16.6 10.2L10.3 9.1A1.4 1.4 0 0 1 9.7 10.9Z",
            svg(
                5.0,
                PenPoint(10.0, 10.0, 0.2),
                PenPoint(22.5, 14.0, 0.6),
                PenPoint(37.0, 13.2, 0.9),
                PenPoint(51.0, 25.0, 0.4),
                PenPoint(60.4, 41.7, 0.1)
            )
        )
        assertEquals(
            "M101.1 202.2Q139.7 184.5 156.6 195.8L173.6 207A2.5 2.5 0 0 1 176.4 203Q140.3 175.5 119.6 186.6" +
                "L98.9 197.8A2.5 2.5 0 0 1 101.1 202.2Z",
            svg(9.0, PenPoint(100.0, 200.0, 0.0), PenPoint(140.0, 180.0, 0.0), PenPoint(175.0, 205.0, 0.0))
        )
        assertEquals(
            "M0 1.1L200 2.1A0.8 0.8 0 0 1 200 -0.1L0 -1.1A0.8 0.8 0 0 1 0 1.1Z",
            svg(3.0, PenPoint(0.0, 0.0, 0.75), PenPoint(200.0, 1.0, 0.75))
        )
    }

    @Test
    fun aNearlyStraightLineStraightensInTheDrawingsUnits() {
        val shaky = listOf(PenPoint(0.0, 0.0, 0.4), PenPoint(50.0, 3.0, 0.0), PenPoint(100.0, -2.0, 0.6))
        assertEquals(listOf(PenPoint(0.0, 0.0, 0.5), PenPoint(100.0, -2.0, 0.5)), straightened(shaky, 1.0))
        val bent = listOf(PenPoint(0.0, 0.0, 0.0), PenPoint(50.0, 30.0, 0.0), PenPoint(100.0, 0.0, 0.0))
        assertNull(straightened(bent, 1.0))
        assertNull(straightened(shaky, 5.0))
    }

    private fun svg(width: Double, vararg points: PenPoint) =
        SvgOutline().also { outline(points.toList(), width, it) }.toString()
}

/** The outline as the page writes it, to the tenth of a unit. */
private class SvgOutline : OutlineSink {
    private val path = StringBuilder()

    override fun moveTo(x: Double, y: Double) {
        path.append('M').append(text(rounded(x))).append(' ').append(text(rounded(y)))
    }

    override fun quadTo(x1: Double, y1: Double, x: Double, y: Double) {
        path.append('Q').append(text(rounded(x1))).append(' ').append(text(rounded(y1))).append(' ')
            .append(text(rounded(x))).append(' ').append(text(rounded(y)))
    }

    override fun lineTo(x: Double, y: Double) {
        path.append('L').append(text(rounded(x))).append(' ').append(text(rounded(y)))
    }

    override fun arcTo(radius: Double, x: Double, y: Double) {
        path.append('A').append(text(radius)).append(' ').append(text(radius)).append(" 0 0 1 ")
            .append(text(rounded(x))).append(' ').append(text(rounded(y)))
    }

    override fun dot(x: Double, y: Double, radius: Double) {
        val r = text(radius)
        path.append('M').append(text(rounded(x - radius))).append(' ').append(text(rounded(y)))
            .append("a$r $r 0 1 0 ${text(radius * 2)} 0a$r $r 0 1 0 ${text(-radius * 2)} 0")
    }

    override fun close() {
        path.append('Z')
    }

    override fun toString() = path.toString()

    // As JavaScript writes numbers: whole ones without a fraction.
    private fun text(value: Double) = if (value % 1.0 == 0.0) value.toLong().toString() else value.toString()
}
