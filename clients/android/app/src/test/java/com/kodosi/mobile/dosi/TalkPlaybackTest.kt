package com.kodosi.mobile.dosi

import com.kodosi.mobile.dosi.TalkPlayback.Sounded
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlin.concurrent.thread
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class TalkPlaybackTest {
    private fun sound(samples: Int) = FloatArray(samples) { 0.1f }

    @Test
    fun eachSentenceStartsWithItsFirstPlayedSampleAndEndsWithItsLast() {
        val playback = TalkPlayback()
        playback.sound(0, sentence = 1, sound(1_000))
        playback.sound(0, sentence = 1, sound(500))
        assertEquals(emptyList<Sounded>(), playback.played(0))
        assertEquals(listOf(Sounded(1, ended = false)), playback.played(200))

        playback.ended(0, sentence = 1)
        playback.sound(0, sentence = 2, sound(800))
        assertEquals(emptyList<Sounded>(), playback.played(1_499))
        assertEquals(listOf(Sounded(1, ended = true)), playback.played(1_500))
        assertEquals(listOf(Sounded(2, ended = false)), playback.played(1_501))

        assertEquals(emptyList<Sounded>(), playback.played(2_300))
        playback.ended(0, sentence = 2)
        assertEquals(listOf(Sounded(2, ended = true)), playback.played(2_300))
    }

    @Test
    fun aHushDropsWhatWaitsAndTheCountOfPlayedSamplesStartsAgainWithTheLoudspeaker() {
        val playback = TalkPlayback()
        playback.sound(0, sentence = 1, sound(1_000))
        playback.ended(0, sentence = 1)
        playback.sound(0, sentence = 2, sound(1_000))
        assertEquals(1_000, playback.next()?.size)
        assertEquals(listOf(Sounded(1, ended = false)), playback.played(400))

        playback.hush(1)
        playback.sound(0, sentence = 2, sound(300))
        playback.sound(1, sentence = 3, sound(600))
        playback.ended(1, sentence = 3)
        assertNull(playback.next())
        assertEquals(emptyList<Sounded>(), playback.played(900))

        assertEquals(true, playback.takeHush())
        assertEquals(false, playback.takeHush())
        assertEquals(600, playback.next()?.size)
        assertNull(playback.next())
        assertEquals(listOf(Sounded(3, ended = false)), playback.played(1))
        assertEquals(listOf(Sounded(3, ended = true)), playback.played(600))
    }

    @Test
    fun theLoudspeakerWaitsWhileItHasNothingToDoAndWakesForSoundAHushAndTheEnd() {
        val playback = TalkPlayback()
        fun waits(): CountDownLatch {
            val woke = CountDownLatch(1)
            thread {
                playback.awaitWork()
                woke.countDown()
            }
            return woke
        }

        var woke = waits()
        assertFalse(woke.await(100, TimeUnit.MILLISECONDS))
        playback.sound(0, sentence = 1, sound(100))
        assertTrue(woke.await(5, TimeUnit.SECONDS))

        playback.next()
        playback.ended(0, sentence = 1)
        assertTrue(waits().await(5, TimeUnit.SECONDS))
        playback.played(100)

        woke = waits()
        assertFalse(woke.await(100, TimeUnit.MILLISECONDS))
        playback.hush(1)
        assertTrue(woke.await(5, TimeUnit.SECONDS))
        playback.takeHush()

        woke = waits()
        assertFalse(woke.await(100, TimeUnit.MILLISECONDS))
        playback.close()
        assertTrue(woke.await(5, TimeUnit.SECONDS))
    }

    @Test
    fun aSentenceWithNoSoundStartsAndEndsWhenTheSoundBeforeItPlayed() {
        val playback = TalkPlayback()
        playback.sound(0, sentence = 1, sound(400))
        playback.ended(0, sentence = 1)
        playback.ended(0, sentence = 2)
        assertEquals(listOf(Sounded(1, ended = false)), playback.played(399))
        assertEquals(
            listOf(Sounded(1, ended = true), Sounded(2, ended = false), Sounded(2, ended = true)),
            playback.played(400)
        )
    }
}
