package com.kodosi.mobile.canvas

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class VideoPacerTest {
    @Test
    fun continuousUpdatesCannotMoveTheRefreshDeadlineOrReplayAFrame() {
        val pacer = VideoPacer()
        val discarded = mutableListOf<Int>()
        val second = 1_000_000_000L
        assertEquals(0L, pacer.offer(1, 0L, second) { discarded += it })
        pacer.shown(0L)
        assertEquals(800L, pacer.offer(2, 200_000_000L, second) { discarded += it })
        assertEquals(1L, pacer.offer(3, second - 1, second) { discarded += it })
        assertEquals(0L, pacer.offer(4, second, second) { discarded += it })
        assertEquals(listOf(2, 3), discarded)
        assertNull(pacer.take())
    }

    @Test
    fun switchingOutOfPaperModeNeverReplaysAnOlderImage() {
        val pacer = VideoPacer()
        pacer.shown(0L)
        val discarded = mutableListOf<Int>()
        pacer.offer(10, 100L, 1_000_000L) { discarded += it }
        assertEquals(0L, pacer.offer(11, 101L, 0L) { discarded += it })
        assertEquals(listOf(10), discarded)
        assertNull(pacer.take())
        pacer.offer(12, 105L, 1_000_000L) { discarded += it }
        assertEquals(12, pacer.take())
        assertNull(pacer.take())
    }

    @Test
    fun inputAndNewStreamsCanShowTheFirstPictureImmediately() {
        val pacer = VideoPacer()
        val discarded = mutableListOf<Int>()
        pacer.shown(0L)
        assertEquals(900L, pacer.offer(5, 100_000_000L, 1_000_000_000L) { discarded += it })
        assertEquals(0L, pacer.offer(6, 400_000_000L, 333_000_000L) { discarded += it })
        pacer.shown(400_000_000L)
        assertEquals(0L, pacer.offer(7, 400_000_001L, 0L) { discarded += it })
        assertEquals(listOf(5), discarded)
        assertNull(pacer.take())
        pacer.reset()
        assertEquals(0L, pacer.offer(8, 400_000_002L, 1_000_000_000L) { discarded += it })
    }
}
