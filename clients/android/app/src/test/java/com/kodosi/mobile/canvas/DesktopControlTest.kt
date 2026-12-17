package com.kodosi.mobile.canvas

import com.kodosi.mobile.runtime.Ffi
import com.kodosi.mobile.runtime.RuntimeJson
import com.kodosi.mobile.runtime.SentCommands
import com.kodosi.mobile.runtime.TestWords
import com.kodosi.mobile.runtime.answer
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.runtime.string
import com.kodosi.mobile.sessions.RuntimeSession
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.async
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runTest
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class DesktopControlTest {
    private val sent = SentCommands()
    private val session = RuntimeSession(
        id = "session",
        incarnationId = "process",
        kind = RuntimeSession.Kind.REMOTE,
        name = "Session",
        isOwner = true,
        status = RuntimeSession.Status.RUNNING,
        connectionState = RuntimeSession.Connection.CONNECTED,
        isWorking = false
    )
    private val computer = DesktopState.Computer("target", "Computer")
    private val idle = RuntimeJson.decodeFromString<DesktopState>(
        """{"phase":"idle","generation":0,"revision":null,"run":null,"window":null,
            "activity":null,"marker":null,"mine":false,"inputGeneration":null,"canResume":false,
            "watching":[],"driver":null,"watchable":true,"result":null}"""
    )
    private val human = idle.copy(
        phase = "human",
        generation = 1,
        revision = 1,
        run = "run",
        computer = computer,
        mine = true,
        inputGeneration = 1,
        canResume = true
    )
    private val voice = human.copy(phase = "live", generation = 2, revision = 2, inputGeneration = 3)

    private fun TestScope.lastIntent(): JsonObject {
        testScheduler.runCurrent()
        return sent.last("canvas.request").getValue("request").jsonObject.getValue("intent").jsonObject
    }

    private fun TestScope.reply(state: DesktopState, request: JsonObject = sent.last("canvas.request")) {
        val body = """"answer":{"answer":"desktop","state":${RuntimeJson.encodeToString(state)}}"""
        sent.sink.receive(answer("canvas.result", request.string("requestId"), "canvas.request", body))
        testScheduler.runCurrent()
    }

    private suspend fun TestScope.decisions(control: DesktopControl) {
        val ready = async(start = CoroutineStart.UNDISPATCHED) { control.liveReady() }
        assertEquals(fields("do" to "liveReady"), lastIntent())
        reply(idle.copy(decisions = true))
        assertTrue(ready.await())
    }

    @OptIn(ExperimentalCoroutinesApi::class)
    @Test
    fun aBusyWindowReadRecoversWithoutAnotherRevisionAndStopsOnSharing() = runTest {
        val store = CanvasStore(sent.sink, TestWords, backgroundScope)
        val active = session.copy(canvas = Canvas(desktopRevision = 1))
        sent.result = Ffi.BUSY
        val control = store.desktop(active)
        assertEquals(fields("do" to "state"), lastIntent())
        sent.result = Ffi.OK
        testScheduler.advanceTimeBy(5000)
        assertEquals(2, sent.commands.size)
        assertEquals(fields("do" to "state"), lastIntent())
        reply(human)
        assertEquals(human, control.state.value)
        assertNull(control.failure.value)

        sent.result = Ffi.BUSY
        store.observe(listOf(session.copy(canvas = Canvas(desktopRevision = 2))))
        testScheduler.runCurrent()
        store.observe(listOf(active.copy(sharedWith = listOf("friend"))))
        testScheduler.advanceTimeBy(5000)
        assertEquals(3, sent.commands.size)
        assertNull(control.state.value)
    }

    @OptIn(ExperimentalCoroutinesApi::class)
    @Test
    fun restoringPipesRechecksTheSameRevisionWithoutRestoringAnOldWriter() = runTest {
        val store = CanvasStore(sent.sink, TestWords, backgroundScope)
        val active = session.copy(canvas = Canvas(desktopRevision = 1))
        sent.result = Ffi.BUSY
        val control = store.desktop(active)
        testScheduler.advanceTimeBy(5000)
        assertEquals(2, sent.commands.size)
        sent.result = Ffi.OK
        store.renewPipes()
        store.observe(listOf(active))
        assertEquals(fields("do" to "state"), lastIntent())
        assertEquals(3, sent.commands.size)
        reply(human.copy(mine = false, inputGeneration = null, canResume = false))
        assertNull(control.failure.value)
        assertFalse(control.state.value!!.mine)
        assertFalse(control.watching.value)
    }

    @Test
    fun windowRevisionsCoalesceWithoutAcceptingAnOutdatedWriter() = runTest {
        val store = CanvasStore(sent.sink, TestWords, backgroundScope)
        val control = store.desktop(session.copy(canvas = Canvas(desktopRevision = 1)))
        testScheduler.runCurrent()
        for (revision in 2L..8L) {
            store.observe(listOf(session.copy(canvas = Canvas(desktopRevision = revision))))
            testScheduler.runCurrent()
        }
        assertEquals(1, sent.commands.size)
        reply(human)
        assertNull(control.state.value)
        assertEquals(2, sent.commands.size)
        reply(human.copy(generation = 8, revision = 8, inputGeneration = 8))
        control.watch()
        assertTrue(control.watching.value)
        store.observe(listOf(session))
        testScheduler.runCurrent()
        assertNull(control.state.value)
        assertFalse(control.watching.value)
        assertEquals(2, sent.commands.size)
    }

    @Test
    fun watchingDoesNotInterruptTheAgentAndOnlyItsWriterCanResume() = runTest {
        val store = CanvasStore(sent.sink, TestWords, backgroundScope)
        val control = store.desktop(session.copy(canvas = Canvas(desktopRevision = 1)))
        testScheduler.runCurrent()
        reply(human.copy(phase = "agent", mine = false, canResume = false, inputGeneration = 2))
        control.watch()
        assertTrue(control.watching.value)
        control.resume()
        assertEquals(fields("do" to "state"), lastIntent())
        store.observe(listOf(session.copy(canvas = Canvas(desktopRevision = 2))))
        testScheduler.runCurrent()
        reply(human.copy(generation = 2, revision = 2, inputGeneration = 2))
        control.resume()
        assertEquals(fields("do" to "resume", "run" to "run", "generation" to 2), lastIntent())
    }

    @Test
    fun sharingDuringSpeechDiscardsTheReplyAndAllPendingInput() = runTest {
        val store = CanvasStore(sent.sink, TestWords, backgroundScope)
        val control = store.desktop(session.copy(canvas = Canvas(desktopRevision = 1)))
        testScheduler.runCurrent()
        reply(human)
        control.watch()
        decisions(control)
        control.startTakeover(human)
        assertEquals(fields("do" to "liveStart", "run" to "run", "generation" to 1), lastIntent())
        reply(voice)
        val grant = requireNotNull(control.takeover.value)
        val reading = async(start = CoroutineStart.UNDISPATCHED) {
            runCatching { control.liveRequest(grant, "liveRead") }
        }
        assertEquals(fields("do" to "liveRead", "run" to "run", "generation" to 2), lastIntent())
        store.observe(listOf(session.copy(sharedWith = listOf("friend"))))
        reply(voice.copy(controls = listOf(DesktopState.Control("ref", "Play", "button"))))
        assertTrue(reading.await().exceptionOrNull() is CancellationException)
        assertNull(control.takeover.value)
        assertFalse(control.liveReady())
        val press = runCatching { control.liveRequest(grant, "liveAct", "reference" to "ref") }
        assertTrue(press.exceptionOrNull() is CancellationException)
        assertEquals(fields("do" to "liveRead", "run" to "run", "generation" to 2), lastIntent())
    }

    @Test
    fun aConcurrentWindowReadDoesNotEraseATakeoverRefusal() = runTest {
        val store = CanvasStore(sent.sink, TestWords, backgroundScope)
        val control = store.desktop(session.copy(canvas = Canvas(desktopRevision = 1)))
        testScheduler.runCurrent()
        reply(human)
        control.watch()
        decisions(control)
        control.startTakeover(human)
        assertEquals(fields("do" to "liveStart", "run" to "run", "generation" to 1), lastIntent())
        val launch = sent.last("canvas.request")
        store.observe(listOf(session.copy(canvas = Canvas(desktopRevision = 2))))
        assertEquals(fields("do" to "state"), lastIntent())
        val refused = human.copy(revision = 2, result = "refused")
        reply(refused, launch)
        reply(human.copy(revision = 2))
        assertEquals(TestWords.takeoverFailed, control.failure.value)
        assertEquals(refused, control.state.value)
        assertNull(control.takeover.value)

        store.observe(listOf(session.copy(canvas = Canvas(desktopRevision = 3))))
        assertEquals(fields("do" to "state"), lastIntent())
        reply(human.copy(revision = 3))
        assertNull(control.failure.value)
        assertEquals(3L, control.state.value?.revision)
    }

    @Test
    fun aFailedTakeoverReportsOnceEvenWhenTheWindowClosesBeforeItsReply() = runTest {
        val notices = mutableListOf<String>()
        sent.sink.onFailure = { notices += it }
        for (early in listOf(false, true)) {
            notices.clear()
            val store = CanvasStore(sent.sink, TestWords, backgroundScope)
            val control = store.desktop(session.copy(canvas = Canvas(desktopRevision = 1)))
            testScheduler.runCurrent()
            reply(human)
            control.watch()
            decisions(control)
            control.startTakeover(human)
            assertEquals(fields("do" to "liveStart", "run" to "run", "generation" to 1), lastIntent())
            if (early) store.observe(listOf(session))
            reply(human.copy(phase = "stopping", revision = 2, result = "target_gone"))
            if (!early) store.observe(listOf(session))
            assertEquals(1, notices.size)
            assertNull(control.takeover.value)
            assertFalse(control.watching.value)
        }
    }

    @Test
    fun restoredStateAndALateTakeoverAfterClosingTheViewerNeverOpenTheMicrophone() = runTest {
        val store = CanvasStore(sent.sink, TestWords, backgroundScope)
        val control = store.desktop(session.copy(canvas = Canvas(desktopRevision = 2)))
        testScheduler.runCurrent()
        reply(voice)
        control.watch()
        assertTrue(control.watching.value)
        assertNull(control.takeover.value)
        store.observe(listOf(session.copy(canvas = Canvas(desktopRevision = 3))))
        testScheduler.runCurrent()
        val current = human.copy(phase = "agent", mine = false, revision = 3, generation = 3, inputGeneration = 4)
        reply(current)
        decisions(control)
        control.startTakeover(current)
        assertEquals(fields("do" to "liveStart", "run" to "run", "generation" to 3), lastIntent())
        control.hide()
        reply(voice.copy(revision = 4, generation = 4))
        assertNull(control.takeover.value)
        assertEquals(fields("do" to "stop", "run" to "run"), lastIntent())
    }

    @Test
    fun decisionsOnlyResolveUnmatchedPhrasesWithinTheCurrentOffer() = runTest {
        val play = DesktopState.Control("one", "Play", "button")
        val next = DesktopState.Control("two", "Next", "button")
        val offer = voice.copy(controls = listOf(play, next))
        val local: suspend (String) -> String? = { error("No model call for exact or absent choices") }
        assertEquals(play, offer.copy(choice = "one").liveChoice(local))
        assertNull(offer.liveChoice(local))
        assertNull(offer.copy(choice = "old").liveChoice(local))
        val unmatched = offer.copy(target = "start the video")
        assertEquals(
            next,
            unmatched.liveChoice { basis ->
                assertEquals("one", basis)
                "two"
            }
        )
        assertNull(unmatched.liveChoice { "stale" })
        assertNull(unmatched.copy(controls = listOf(play, play.copy(label = "Other"))).liveChoice { "one" })
    }
}
