package com.kodosi.mobile.chat

import android.app.Application
import com.kodosi.mobile.runtime.SentCommands
import com.kodosi.mobile.runtime.event
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.runtime.string
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.runTest
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class)
class SpeechAccountTest {
    private val sent = SentCommands()
    private val enabled = event("speech.state", """"revision":5,"enabled":true,"region":"us"""")
    private val source = fields("kind" to "dictation", "languages" to listOf("en"))
    private val flush = fields("kind" to "flush")

    @Test
    fun consentAndAccountChangesRetireTheOldStream() = runTest {
        sent.sink.setAccount("owner", 1)
        val speech = SpeechAccount(sent.sink, backgroundScope) { error(it) }
        speech.receive(enabled)
        var closed = 0
        fun stream(revision: Long) = speech.Stream(revision, { error("late frame") }, { closed++ })
        val stale = stream(4)
        stale.open(source)
        testScheduler.runCurrent()
        assertTrue(sent.commands.isEmpty())
        assertFalse(stale.send(flush))
        val first = stream(5)
        first.open(source)
        testScheduler.runCurrent()
        sent.reply("speech.open")
        testScheduler.runCurrent()
        val id = sent.last("speech.open").string("stream")
        speech.receive(event("speech.state", """"revision":6,"enabled":false,"region":"us""""))
        speech.receive(event("speech.frame", """"stream":"$id","frame":{"kind":"words","text":"late"}"""))
        assertFalse(first.send(flush))
        assertEquals(2, closed)
        speech.receive(enabled)
        val old = stream(5)
        sent.sink.setAccount("owner", 2)
        old.open(source)
        testScheduler.runCurrent()
        assertFalse(old.send(flush))
        assertEquals(listOf("speech.open"), sent.types)
    }

    @Test
    fun interruptCancelsOnceAndTurningSpeechOffOmitsTheKey() = runTest {
        sent.sink.setAccount("owner", 1)
        val speech = SpeechAccount(sent.sink, backgroundScope) { error(it) }
        speech.receive(enabled)
        val stream = speech.Stream(5, {}, {})
        stream.open(source)
        testScheduler.runCurrent()
        sent.reply("speech.open")
        testScheduler.runCurrent()
        speech.interruptStreams()
        speech.interruptStreams()
        assertFalse(stream.send(flush))
        assertEquals(listOf("speech.open", "speech.feed"), sent.types)
        assertEquals("cancel", sent.last("speech.feed").getValue("feed").jsonObject.string("kind"))
        val saving = launch(start = CoroutineStart.UNDISPATCHED) { speech.save(false, "discard", "us", "Emma") }
        assertFalse("key" in sent.last("speech.save"))
        sent.reply("speech.save")
        saving.join()
    }
}
