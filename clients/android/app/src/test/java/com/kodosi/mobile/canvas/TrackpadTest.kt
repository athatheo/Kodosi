package com.kodosi.mobile.canvas

import androidx.compose.ui.geometry.Offset
import org.junit.Assert.assertEquals
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test

class TrackpadTest {
    @Test
    fun movementStaysOnTheVisibleDesktopWithLetterboxing() {
        val placement = Placement(1920f, 1080f, FrameRegion(100f, 50f, 800f, 500f))
        val start = placement.trackpadPoint(Offset.Zero, Offset.Zero, 400f, 800f, panning = false)
        assertEquals(Offset(500f, 300f), start)
        assertEquals(Offset(540f, 280f), placement.trackpadPoint(start, Offset(20f, -10f), 400f, 800f, panning = false))
        val edge = placement.trackpadPoint(start, Offset(5000f, -5000f), 400f, 800f, panning = false)
        assertEquals(Offset(899.5f, 50f), edge)
    }

    @Test
    fun zoomedTrackpadFollowsTheApproachedEdgeAndPreservesDragCoordinates() {
        val viewWidth = 400f
        val viewHeight = 800f
        fun placement(zoom: VideoZoom) = checkNotNull(zoom.placement(1920f, 1080f, viewWidth, viewHeight))
        val center = Offset(200f, 400f)
        val full = VideoZoom()
        val zoom = full.moved(placement(full), viewWidth, viewHeight, center, center, 3f, 4f)
        val before = placement(zoom)
        val delta = Offset(250f, 0f)
        val point = checkNotNull(before.trackpadPoint(null, delta, viewWidth, viewHeight, panning = true))
        assertTrue(point.x > before.look.x + before.look.width)
        val next = zoom.following(point, delta, before)
        val moved = placement(next)
        assertTrue(point.x in moved.look.x..<moved.look.x + moved.look.width)
        assertEquals(before.look.y, moved.look.y)
        val at = moved.viewPoint(point, viewWidth, viewHeight)
        assertEquals(point, moved.sourcePoint(at.x, at.y, viewWidth, viewHeight, clamped = false))
        assertSame(next, next.following(point, Offset.Zero, moved))
        assertSame(next, next.following(point, Offset(-1f, 0f), moved))
        val far = Offset(5000f, -5000f)
        val corner = checkNotNull(moved.trackpadPoint(point, far, viewWidth, viewHeight, panning = true))
        assertEquals(Offset(1919.5f, 0f), corner)
        val edge = next.following(corner, far, moved)
        assertEquals(1920f, placement(edge).look.x + placement(edge).look.width)
        assertSame(edge, edge.following(corner, far, placement(edge)))
    }
}
