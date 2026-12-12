package com.kodosi.mobile.notes

import org.junit.Assert.assertEquals
import org.junit.Test

class StrokeSamplesTest {
    @Test
    fun strokeKeepsCoordinatesAndPressureInPageUnits() {
        val points = listOf(PenPoint(25.32, 4.25, 0.8138), PenPoint(-2.14, 500.18, 0.0))
        assertEquals("12.7,2.1,0.814,-1.1,250.1,0.0", strokeSamples(points, 2f))
        assertEquals("", strokeSamples(emptyList(), 1f))
    }
}
