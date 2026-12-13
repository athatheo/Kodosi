package com.kodosi.mobile.canvas

import com.kodosi.mobile.runtime.Ffi
import com.kodosi.mobile.runtime.SentCommands
import com.kodosi.mobile.runtime.event
import com.kodosi.mobile.runtime.string
import java.util.Base64
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.async
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class DocumentLinkTest {
    private val sent = SentCommands()
    private val scope = TestScope()
    private val link = DocumentLink(sent.sink, scope, "terminal", "file") {}

    @Test
    fun deliversACompleteFrameOnceThePipeOpensAndIgnoresTheOldPipeAfterAnotherOpen() = scope.runTest {
        val frames = mutableListOf<String>()
        link.onFrame = { frames += it.decodeToString() }
        val old = open()
        frame(old, 0, false, "early")
        opened(old)
        frame(old, 0, true, "a")
        assertEquals(emptyList<String>(), frames)
        frame(old, 1, false, "b")
        assertEquals(listOf("ab"), frames)

        val current = open()
        opened(current)
        frame(old, 2, false, "old")
        frame(current, 0, false, "new")
        assertEquals(listOf("ab", "new"), frames)
    }

    @Test
    fun aSequenceGapOpensThePipeAgainAndThePartsOnTheirWayGoNowhere() = scope.runTest {
        val news = mutableListOf<DocumentLink.News>()
        val frames = mutableListOf<String>()
        link.onNews = { news += it }
        link.onFrame = { frames += it.decodeToString() }
        val pipe = open()
        opened(pipe)
        frame(pipe, 0, true, "a")
        frame(pipe, 2, false, "b")
        assertEquals(listOf("document.close", "document.open"), sent.types.takeLast(2))
        assertEquals(pipe, sent.last("document.close").string("pipe"))
        val fresh = sent.last("document.open").string("pipe")
        frame(pipe, 3, false, "late")
        sent.reply("document.open")
        opened(fresh)
        frame(pipe, 0, false, "stale snapshot")
        link.receive(event("document.closed", """"pipe":"$pipe""""))
        frame(fresh, 0, false, "again")
        assertEquals(listOf("again"), frames)
        assertEquals(listOf(DocumentLink.News.Open, DocumentLink.News.Lost(null), DocumentLink.News.Open), news)
    }

    @Test
    fun pressureOnAMoveKeepsTheStreamAvailableForTheRelease() = scope.runTest {
        val pipe = open()
        opened(pipe)
        sent.result = Ffi.BUSY
        assertFalse(link.send(byteArrayOf(0), motion = true))
        sent.result = Ffi.OK
        assertTrue(link.send(byteArrayOf(1)))
        assertEquals(pipe, sent.last("document.send").string("pipe"))
        assertFalse("document.close" in sent.types)
    }

    @Test
    fun onlyReportsSuccessForAnOpenPipeThatAcceptedEveryPart() = scope.runTest {
        val reply = "reply".encodeToByteArray()
        assertFalse(link.send(reply))
        val pipe = open()
        assertFalse(link.send(reply))
        opened(pipe)
        assertTrue(link.send(ByteArray(256 * 1024 + 1)))
        assertEquals(2, sent.types.count { it == "document.send" })
        val news = mutableListOf<DocumentLink.News>()
        link.onNews = { news += it }
        sent.result = Ffi.BUSY
        assertFalse(link.send(reply))
        assertEquals(DocumentLink.News.Closed, news.last())
        assertFalse(link.send(reply))
        assertEquals(3, sent.types.count { it == "document.send" })
    }

    private suspend fun TestScope.open(): String {
        val opening = async(start = CoroutineStart.UNDISPATCHED) { link.open() }
        val pipe = sent.last("document.open").string("pipe")
        sent.reply("document.open")
        opening.await()
        return pipe
    }

    private fun opened(pipe: String) {
        link.receive(event("document.opened", """"pipe":"$pipe""""))
    }

    private fun frame(pipe: String, sequence: Int, more: Boolean, text: String) {
        val data = Base64.getEncoder().encodeToString(text.encodeToByteArray())
        link.receive(
            event("document.frame", """"pipe":"$pipe","sequence":$sequence,"more":$more,"data":"$data"""")
        )
    }
}
