package com.kodosi.mobile.runtime

import com.kodosi.mobile.canvas.VideoPipes
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class RuntimeHandleTest {
    @Test
    fun stoppingReleasesTheSpeakerBeforeAnyLateAudioCallbacks() {
        val runtime = RuntimeHandle(VideoPipes(SentCommands().sink))
        val played = mutableListOf<Long>()
        runtime.talkSpeaker = object : TalkSpeaker {
            override fun sound(wave: Long, sentence: Long, samples: FloatArray) {
                played += wave
            }

            override fun ended(wave: Long, sentence: Long) = error("unexpected sentence")

            override fun hush(wave: Long) = error("unexpected hush")
        }
        runtime.onTalkSound(1, Ffi.TALK_SOUND, 3, floatArrayOf(0f))
        runtime.stop()
        runtime.onTalkSound(2, Ffi.TALK_SOUND, 4, floatArrayOf(0f))
        runtime.onTalkSound(2, Ffi.TALK_SENTENCE_END, 4, floatArrayOf())
        runtime.onTalkSound(2, Ffi.TALK_HUSH, 0, floatArrayOf())
        assertEquals(listOf(1L), played)
        assertNull(runtime.talkSpeaker)
    }
}
