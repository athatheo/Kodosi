package com.kodosi.mobile.canvas

import androidx.compose.ui.geometry.Offset
import org.junit.Assert.assertEquals
import org.junit.Test

class TrackpadTest {
    @Test
    fun movementStaysOnTheVisibleDesktopWithLetterboxing() {
        val placement = Placement(1920f, 1080f, FrameRegion(100f, 50f, 800f, 500f))
        val start = placement.trackpadPoint(Offset.Zero, Offset.Zero, 400f, 800f)
        assertEquals(Offset(500f, 300f), start)
        assertEquals(Offset(540f, 280f), placement.trackpadPoint(start, Offset(20f, -10f), 400f, 800f))
        assertEquals(Offset(899.5f, 50f), placement.trackpadPoint(start, Offset(5000f, -5000f), 400f, 800f))
    }
}
