package com.kodosi.mobile.sessions

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import com.kodosi.mobile.AndroidWords
import com.kodosi.mobile.runtime.CommandSink
import com.kodosi.mobile.runtime.Ffi
import com.kodosi.mobile.runtime.RuntimeEvent
import com.kodosi.mobile.runtime.RuntimeJson
import com.kodosi.mobile.runtime.TerminalLink
import com.kodosi.mobile.runtime.TerminalRuntime
import java.nio.ByteBuffer
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.joinAll
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class TerminalConnectionTest {
    @Test
    fun inputIncludingReturnMustFitOneRuntimeWrite() = runBlocking {
        Fixture().use { fixture ->
            val link = withTimeout(5_000) { fixture.runtime.connections.receive() }
            assertEquals(Ffi.OK, install(link))
            fixture.runtime.succeed(link)
            val paste = ByteArray(1024 * 1024) { 'a'.code.toByte() }
            assertFalse(fixture.connection.send(paste + '\r'.code.toByte()))
            assertTrue(fixture.connection.send(paste))
            assertArrayEquals(paste, withTimeout(5_000) { fixture.runtime.inputs.receive() })
        }
    }

    @Test
    fun aRejectedInputInvalidatesTheLinkBeforeLaterKeystrokes() = runBlocking {
        Fixture().use { fixture ->
            val link = withTimeout(5_000) { fixture.runtime.connections.receive() }
            fixture.runtime.inputResult = Ffi.STALE_SUBSCRIPTION
            assertTrue(fixture.connection.send("first".encodeToByteArray()))
            assertTrue(fixture.connection.send("\r".encodeToByteArray()))
            assertEquals(Ffi.OK, install(link))
            fixture.runtime.succeed(link)
            withTimeout(5_000) { fixture.connection.state.first { it is TerminalConnection.State.Failed } }
            assertEquals(Ffi.STALE_SUBSCRIPTION, install(link))
            assertArrayEquals("first".encodeToByteArray(), fixture.runtime.inputs.tryReceive().getOrThrow())
            assertTrue(fixture.runtime.inputs.tryReceive().isFailure)
        }
    }

    @Test
    fun inputWaitsForItsCheckpointAndConnectResultAndKeepsItsOrder() = runBlocking {
        Fixture().use { fixture ->
            val link = withTimeout(5_000) { fixture.runtime.connections.receive() }
            assertTrue(fixture.connection.send("first".encodeToByteArray()))
            assertTrue(fixture.connection.send("second".encodeToByteArray()))
            assertTrue(fixture.runtime.inputs.tryReceive().isFailure)

            assertEquals(Ffi.OK, install(link))
            assertEquals(TerminalConnection.State.Connecting, fixture.connection.state.value)
            fixture.runtime.succeed(link)
            assertArrayEquals("first".encodeToByteArray(), withTimeout(5_000) { fixture.runtime.inputs.receive() })
            assertArrayEquals("second".encodeToByteArray(), withTimeout(5_000) { fixture.runtime.inputs.receive() })
            assertTrue(fixture.connection.send("third".encodeToByteArray()))
            assertArrayEquals("third".encodeToByteArray(), withTimeout(5_000) { fixture.runtime.inputs.receive() })
        }
    }

    @Test
    fun closingDiscardsUnsentInputAndRejectsALateCheckpoint() = runBlocking {
        for (checkpointInstalled in listOf(false, true)) {
            Fixture().use { fixture ->
                val link = withTimeout(5_000) { fixture.runtime.connections.receive() }
                assertTrue(fixture.connection.send("never".encodeToByteArray()))
                if (checkpointInstalled) assertEquals(Ffi.OK, install(link))
                fixture.connection.close()

                fixture.runtime.succeed(link)
                assertEquals(Ffi.STALE_SUBSCRIPTION, install(link))
                withTimeout(5_000) { fixture.scope.coroutineContext[Job]!!.children.toList().joinAll() }
                assertTrue(fixture.runtime.inputs.tryReceive().isFailure)
            }
        }
    }

    @Test
    fun aFocusThatComesBackTakesNoSizeUntilAPersonTouchesTheTerminal() = runBlocking {
        Fixture().use { fixture ->
            val link = withTimeout(5_000) { fixture.runtime.connections.receive() }
            assertEquals(Ffi.OK, install(link))
            fixture.runtime.succeed(link)
            val opened = withTimeout(5_000) { fixture.focuses.receive() }
            assertFalse(opened.returning)
            link.onControl(applied(opened))

            fixture.connection.act()
            val touched = withTimeout(5_000) { fixture.focuses.receive() }
            assertFalse(touched.returning)
            link.onControl(applied(touched))

            fixture.connection.show(false)
            fixture.connection.show(true)
            val back = withTimeout(5_000) { fixture.focuses.receive() }
            assertTrue(back.returning)
            fixture.connection.act()
            assertTrue(fixture.focuses.tryReceive().isFailure)
            link.onControl(applied(back))
            assertFalse(withTimeout(5_000) { fixture.focuses.receive() }.returning)
        }
    }

    @Test
    fun clipboardConsentAppliesOnceToTheSameFocusedTerminal() = runBlocking {
        Fixture().use { fixture ->
            val link = withTimeout(5_000) { fixture.runtime.connections.receive() }
            assertEquals(Ffi.OK, install(link))
            fixture.runtime.succeed(link)
            link.onControl(applied(withTimeout(5_000) { fixture.focuses.receive() }))
            val request = requireNotNull(fixture.connection.clipboardReader())
            fixture.connection.inputFocus(false)
            fixture.connection.inputFocus(true)
            link.onControl(applied(withTimeout(5_000) { fixture.focuses.receive() }))
            assertFalse(request("stale"))
            val replaced = requireNotNull(fixture.connection.clipboardReader())
            val current = requireNotNull(fixture.connection.clipboardReader())
            assertFalse(replaced("replaced"))
            assertTrue(current("abc"))
            assertFalse(current("twice"))
            assertArrayEquals(
                "\u001b]52;c;YWJj\u0007".encodeToByteArray(),
                withTimeout(5_000) { fixture.runtime.inputs.receive() }
            )
        }
    }

    @Test
    fun aKeptScreenTakesNoInputUntilTheTerminalIsLiveAgain() = runBlocking {
        Fixture().use { fixture ->
            val first = withTimeout(5_000) { fixture.runtime.connections.receive() }
            assertEquals(Ffi.OK, install(first))
            fixture.runtime.succeed(first)
            assertFalse(fixture.connection.showsKeptScreen.value)

            fixture.connection.show(false)
            first.onControl("""{"type":"term.closed","reason":"gone"}""".encodeToByteArray())
            assertEquals(TerminalConnection.State.Connecting, fixture.connection.state.value)
            assertTrue(fixture.connection.showsKeptScreen.value)
            fixture.connection.show(true)
            val second = withTimeout(5_000) { fixture.runtime.connections.receive() }
            assertFalse(fixture.connection.send("1\r".encodeToByteArray()))
            assertEquals(Ffi.OK, install(second))
            assertFalse(fixture.connection.send("2\r".encodeToByteArray()))
            fixture.runtime.succeed(second)
            assertEquals(TerminalConnection.State.Rendered, fixture.connection.state.value)
            assertFalse(fixture.connection.showsKeptScreen.value)
            assertTrue(fixture.connection.send("typed".encodeToByteArray()))
            assertArrayEquals("typed".encodeToByteArray(), withTimeout(5_000) { fixture.runtime.inputs.receive() })
        }
    }

    @Test
    fun aParkedTerminalKeepsItsScreenOnlyForTheSameSessionProcessAndOwner() = runBlocking {
        Fixture().use { fixture ->
            val link = withTimeout(5_000) { fixture.runtime.connections.receive() }
            assertEquals(Ffi.OK, install(link))
            fixture.runtime.succeed(link)

            fixture.connection.park()
            assertTrue(fixture.connection.showsKeptScreen.value)
            assertTrue(fixture.connection.keepsScreenOf(fixture.session()))
            fixture.list(owner = "someone-else")
            assertFalse(fixture.connection.keepsScreenOf(fixture.session()))
            fixture.list(incarnation = "next-process")
            assertFalse(fixture.connection.keepsScreenOf(fixture.session()))
            fixture.connection.refresh()
            assertFalse(fixture.connection.showsKeptScreen.value)
        }
    }

    private fun install(link: TerminalLink): Int {
        val context = InstrumentationRegistry.getInstrumentation().context
        val bytes = context.assets.open("visual-checkpoint.snapshot").use { it.readBytes() }
        val checkpoint = ByteBuffer.allocateDirect(bytes.size).put(bytes).apply { flip() }
        return link.onCheckpoint(7, 2, 8, false, checkpoint)
    }

    private fun applied(focus: Focus) =
        """{"type":"term.focusApplied","requestId":"${focus.requestId}"}""".encodeToByteArray()

    private class Focus(command: JsonObject) {
        val requestId = (command["requestId"] as JsonPrimitive).content
        val returning = (command["returning"] as? JsonPrimitive)?.content == "true"
    }

    private class Fixture : AutoCloseable {
        val runtime = InputRuntime()
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Unconfined)
        val focuses = Channel<Focus>(Channel.UNLIMITED)
        private val words = AndroidWords(InstrumentationRegistry.getInstrumentation().targetContext)
        private val commands = CommandSink(words).apply {
            transport = { bytes ->
                val command = RuntimeJson.parseToJsonElement(bytes.decodeToString()) as JsonObject
                if ((command["type"] as JsonPrimitive).content == "session.focus") focuses.trySend(Focus(command))
                Ffi.OK
            }
        }
        private val store = SessionStore(commands)

        init {
            list()
        }

        fun list(incarnation: String = "fixture-process", owner: String = "fixture-owner") {
            store.receive(
                RuntimeEvent.parse(
                    """
                    {"type":"sessions.snapshot","accountUserId":null,"accountEpoch":0,"sessions":[{
                    "id":"fixture","incarnationId":"$incarnation","kind":"remote","name":"Fixture",
                    "ownerUserId":"$owner","isOwner":true,"status":"running","connectionState":"connected",
                    "working":false,"attention":false,"hidden":false,"sharedWith":[],"connectedUsers":[],
                    "prompt":false,"repository":false,"hostName":"Fixture"}]}
                    """.trimIndent().encodeToByteArray()
                )
            )
        }

        fun session() = requireNotNull(store.session("fixture"))

        val connection = TerminalConnection("fixture", runtime, commands, store, scope, words).apply { show(true) }

        override fun close() {
            connection.close()
            scope.cancel()
        }
    }

    private class InputRuntime : TerminalRuntime {
        val connections = Channel<TerminalLink>(Channel.UNLIMITED)
        val inputs = Channel<ByteArray>(Channel.UNLIMITED)
        var inputResult = Ffi.OK

        @Volatile
        private var connected: TerminalLink? = null

        fun succeed(link: TerminalLink) {
            connected = link
            link.onConnectResult(Ffi.OK)
        }

        override fun connect(sessionId: String, link: TerminalLink): Int {
            connections.trySend(link)
            return Ffi.OK
        }

        override fun disconnect(sessionId: String, link: TerminalLink) {
            if (connected === link) connected = null
        }

        override fun input(sessionId: String, incarnationId: String, link: TerminalLink, bytes: ByteArray): Int {
            if (connected !== link) return Ffi.STALE_SUBSCRIPTION
            inputs.trySend(bytes.copyOf())
            return inputResult
        }
    }
}
