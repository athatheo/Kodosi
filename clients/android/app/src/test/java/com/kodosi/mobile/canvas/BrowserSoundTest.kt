package com.kodosi.mobile.canvas

import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class BrowserSoundTest {
    private class Speaker : BrowserSound.Output {
        val packets = mutableListOf<Int>()
        var closed = false

        override fun write(pcm: ShortArray, offset: Int): Int {
            packets.add(pcm[offset].toInt())
            return pcm.size - offset
        }

        override fun close() {
            closed = true
        }
    }

    @Test
    fun partialPlaybackResumesAtTheFirstUnwrittenSample() = runTest {
        val played = mutableListOf<Short>()
        val speaker = object : BrowserSound.Output {
            var blocked = true

            override fun write(pcm: ShortArray, offset: Int): Int {
                if (offset > 0 && blocked) {
                    blocked = false
                    return 0
                }
                val end = minOf(pcm.size, offset + 128)
                for (index in offset until end) played += pcm[index]
                return end - offset
            }

            override fun close() = Unit
        }
        BrowserSound(7, this, { error("unexpected interruption") }) { speaker }.use { listener ->
            val packet = ShortArray(960) { it.toShort() }
            listener.receive(7, packet)
            testScheduler.advanceUntilIdle()
            assertEquals(packet.toList(), played)
        }
    }

    @Test
    fun receivesOnlyTheCurrentStreamAndKeepsTheLatestThreePackets() = runTest {
        val outputs = mutableListOf<Speaker>()
        val listener = BrowserSound(7, this, { error("unexpected interruption") }) { Speaker().also(outputs::add) }
        listener.receive(6, ShortArray(960))
        listener.receive(7, ShortArray(15))
        assertTrue(listener.waiting)
        for (n in 1..8) listener.receive(7, ShortArray(960) { n.toShort() })
        testScheduler.runCurrent()
        assertEquals(listOf(6, 7, 8), outputs.single().packets)
        testScheduler.advanceUntilIdle()
        assertTrue(outputs.single().closed)
        listener.receive(7, ShortArray(960) { 9 })
        testScheduler.runCurrent()
        assertEquals(listOf(9), outputs.last().packets)
        listener.close()
        listener.receive(7, ShortArray(960) { 10 })
        testScheduler.runCurrent()
        assertTrue(outputs.last().closed)
        assertEquals(2, outputs.size)
    }

    @Test
    fun removingHeadphonesDuringSilencePreventsSpeakerPlayback() = runTest {
        val outputs = mutableListOf<Speaker>()
        lateinit var unplug: () -> Unit
        var released = false
        var interrupted = false
        val listener = BrowserSound(8, this, { interrupted = true }, watchRoute = {
            unplug = it
            AutoCloseable { released = true }
        }) { Speaker().also(outputs::add) }
        listener.receive(8, ShortArray(960))
        testScheduler.advanceUntilIdle()
        assertTrue(outputs.single().closed)
        assertTrue(!released)
        unplug()
        listener.receive(8, ShortArray(960))
        testScheduler.runCurrent()
        assertTrue(released && interrupted)
        assertEquals(1, outputs.size)
    }

    @Test
    fun cancellingDuringDeviceStartupReleasesItBeforeTheFirstWrite() = runTest {
        val device = Speaker()
        lateinit var listener: BrowserSound
        listener = BrowserSound(1, this, { error("unexpected interruption") }) {
            listener.close()
            device
        }
        listener.receive(1, ShortArray(960))
        testScheduler.runCurrent()
        assertTrue(device.closed)
        assertTrue(device.packets.isEmpty())
    }
}
