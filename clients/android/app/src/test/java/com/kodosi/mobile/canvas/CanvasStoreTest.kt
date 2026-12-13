package com.kodosi.mobile.canvas

import com.kodosi.mobile.runtime.CommandSink
import com.kodosi.mobile.runtime.SentCommands
import com.kodosi.mobile.runtime.TestWords
import com.kodosi.mobile.runtime.answer
import com.kodosi.mobile.runtime.event
import com.kodosi.mobile.runtime.string
import com.kodosi.mobile.sessions.RuntimeSession
import java.util.Base64
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.async
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

@OptIn(ExperimentalCoroutinesApi::class)
class CanvasStoreTest {
    private val sent = SentCommands()
    private val store = CanvasStore(sent.sink, TestWords, TestScope())
    private val item = CanvasItem("file", "report.txt", "text", revision = 1, bytes = 3, changed = 0)

    @Test
    fun canvasNoticesCompareSnapshotsOfTheSameSessionNotClocksOfDifferentDevices() {
        val first = RuntimeSession(
            id = "first",
            incarnationId = "process",
            kind = RuntimeSession.Kind.REMOTE,
            name = "First",
            status = RuntimeSession.Status.RUNNING,
            connectionState = RuntimeSession.Connection.CONNECTED,
            isWorking = false,
            canvas = Canvas(open = CanvasOpen("already-shown", Long.MAX_VALUE - 1))
        )
        val second = first.copy(id = "second", canvas = null)
        store.observe(listOf(first.copy(connectionState = RuntimeSession.Connection.OFFLINE, canvas = null)))
        store.observe(listOf(first, second))
        assertEquals(emptyMap<String, String>(), store.news.value)
        assertEquals(null, store.newShow(first))

        val show = CanvasOpen("new-file", 100)
        val changed = second.copy(canvas = Canvas(open = show))
        store.observe(listOf(first, changed))
        assertEquals(mapOf("second" to "new-file"), store.news.value)
        assertEquals(show, store.newShow(changed))

        store.saw(changed)
        store.observe(listOf(changed))
        assertEquals(emptyMap<String, String>(), store.news.value)
        assertEquals(null, store.newShow(changed))
    }

    @Test
    fun restartsAStaleReadWithoutMixingRevisionsAndCachesTheResult() = runTest {
        for (oldBytes in 1..2) {
            for (newBytes in 1..3) {
                val session = "terminal-$oldBytes-$newBytes"
                val reading = async(start = CoroutineStart.UNDISPATCHED) { store.content(session, item) }
                part(1, 0, "old".take(oldBytes))
                runCurrent()
                assertEquals(
                    oldBytes.toString(),
                    sent.last("canvas.request")["request"]!!.jsonObject["offset"].toString()
                )
                sent.reply("canvas.request", """"answer":{"answer":"stale","revision":2}""")
                runCurrent()
                val restarted = sent.last("canvas.request")["request"]!!.jsonObject
                assertEquals("0", restarted["offset"].toString())
                assertEquals("2", restarted["revision"].toString())
                part(2, 0, "new".take(newBytes))
                if (newBytes < 3) {
                    runCurrent()
                    part(2, newBytes, "new".drop(newBytes))
                }
                assertEquals("new", reading.await().decodeToString())
                val count = sent.commands.size
                assertEquals("new", store.content(session, item.copy(revision = 2)).decodeToString())
                assertEquals(count, sent.commands.size)
            }
        }
    }

    @Test
    fun rejectsAPartForAnotherFile() = runTest {
        val reading = async(start = CoroutineStart.UNDISPATCHED) {
            runCatching { store.content("terminal", item) }
        }
        part(1, 0, "new", key = "other")
        assertEquals(TestWords.didNotWork, reading.await().exceptionOrNull()?.message)
    }

    @Test
    fun afterTheAppFallsBehindAnOpenPipeAndAPipeWhoseAnswerWentMissingBothStartAgain() = runTest {
        val store = CanvasStore(sent.sink, TestWords, backgroundScope)
        val open = store.link("terminal", "browser")
        val opening = async(start = CoroutineStart.UNDISPATCHED) { open.open() }
        val first = sent.last("document.open").string("pipe")
        sent.reply("document.open")
        opening.await()
        store.receive(event("document.opened", """"pipe":"$first""""))
        val waiting = store.link("other", "browser")
        val registering = async(start = CoroutineStart.UNDISPATCHED) { waiting.open() }
        val second = sent.last("document.open").string("pipe")
        val unanswered = sent.last("document.open").string("requestId")
        sent.commands.clear()

        sent.sink.abandonPending()
        store.renewPipes()
        store.receive(event("document.opened", """"pipe":"$second""""))
        assertFalse(waiting.send(byteArrayOf(1)))
        runCurrent()

        val registrations = sent.commands.filter { it.string("type") == "document.open" }
        assertEquals(2, registrations.size)
        for (next in registrations) {
            val id = next.string("requestId")
            assertEquals(CommandSink.Delivery.CALLER, sent.sink.receive(answer("document.result", id, "document.open")))
            store.receive(event("document.opened", """"pipe":"${next.string("pipe")}""""))
        }
        val late = answer("document.result", unanswered, "document.open")
        assertEquals(CommandSink.Delivery.CALLER, sent.sink.receive(late))
        registering.await()
        for (pipe in listOf(first, second)) store.receive(event("document.closed", """"pipe":"$pipe""""))
        assertTrue(open.send(byteArrayOf(2)))
        assertTrue(waiting.send(byteArrayOf(3)))
    }

    private fun part(revision: Long, offset: Int, bytes: String, key: String = "file") {
        val encoded = Base64.getEncoder().encodeToString(bytes.encodeToByteArray())
        sent.reply(
            "canvas.request",
            """"answer":{"answer":"part","key":"$key","revision":$revision,"offset":$offset,"total":3,"data":"$encoded"}"""
        )
    }
}
