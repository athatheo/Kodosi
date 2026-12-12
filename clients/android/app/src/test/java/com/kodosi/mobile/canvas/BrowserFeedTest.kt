package com.kodosi.mobile.canvas

import com.kodosi.mobile.runtime.SentCommands
import com.kodosi.mobile.runtime.event
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.runtime.string
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.asExecutor
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertSame
import org.junit.Test

@OptIn(ExperimentalCoroutinesApi::class)
class BrowserFeedTest {
    @Test
    fun pointerChangesKeepThePageAndPickerUntilTheNextSnapshot() = runTest {
        val sent = SentCommands()
        val pipes = VideoPipes(sent.sink, StandardTestDispatcher(testScheduler).asExecutor())
        val feed = BrowserFeed(pipes, "terminal", this, emptyList())
        feed.show(true)
        runCurrent()
        val pipe = sent.last("document.open").string("pipe")
        sent.reply("document.open")
        pipes.receive(event("document.opened", """"pipe":"$pipe""""))
        runCurrent()

        val chooser = fields("id" to "current", "several" to true)
        fun pointer(viewer: String, x: Int) =
            fields("viewer" to viewer, "person" to "id", "name" to "A", "x" to x, "y" to 9.25)
        fun send(vararg values: Pair<String, Any?>) {
            pipes.message(pipe, fields(*values).toString().encodeToByteArray())
            runCurrent()
        }

        send("width" to 800, "chooser" to chooser, "pointers" to listOf(pointer("left", 5)))
        val window = feed.window.value
        assertEquals(fields("width" to 800), window)
        send("motion" to listOf(pointer("left", 12), pointer("right", 80)))
        send("motion" to listOf(pointer("left", 23)))
        assertSame(window, feed.window.value)
        assertEquals(chooser, feed.files.state.value.dialog)
        assertEquals(mapOf("left" to pointer("left", 23), "right" to pointer("right", 80)), feed.pointers.value)
        send("width" to 800, "pointers" to emptyList<String>())
        assertEquals(emptyMap<String, Any>(), feed.pointers.value)
        feed.close()
        runCurrent()
    }
}
