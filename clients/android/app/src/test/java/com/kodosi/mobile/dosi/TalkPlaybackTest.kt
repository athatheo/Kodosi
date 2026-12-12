package com.kodosi.mobile.dosi

import com.kodosi.mobile.dosi.TalkPlayback.Sounded
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class TalkPlaybackTest {
    @Test
    fun playbackAcknowledgesOnlyWhatReachedTheEarEvenAcrossInterruptionsAndShutdown() {
        for (size in listOf(1, 64, 320, 960)) {
            val queue = TalkPlayback()
            val part = FloatArray(size)
            queue.sound(0, 1, part)
            queue.sound(0, 1, part)
            queue.ended(0, 1)
            assertEquals(size, queue.next()?.size)
            assertEquals(listOf(Sounded(1, false)), queue.played(size.toLong()))
            queue.hush(1)
            queue.sound(0, 1, part)
            queue.ended(0, 1)
            queue.sound(1, 2, part)
            queue.ended(1, 2)
            assertTrue(queue.played(2L * size).isEmpty())
            assertTrue(queue.takeHush())
            assertEquals(size, queue.next()?.size)
            assertNull(queue.next())
            val heard = (0L..size.toLong()).flatMap(queue::played)
            assertEquals(listOf(Sounded(2, false), Sounded(2, true)), heard)
            assertTrue(queue.played(size.toLong()).isEmpty())

            queue.sound(1, 3, part)
            queue.close()
            queue.ended(1, 3)
            queue.sound(1, 4, part)
            queue.ended(1, 4)
            assertNull(queue.next())
            assertTrue(queue.played(2L * size).isEmpty())
            queue.hush(2)
            assertFalse(queue.takeHush())
        }
    }
}
