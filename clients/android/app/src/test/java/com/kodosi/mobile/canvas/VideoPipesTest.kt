package com.kodosi.mobile.canvas

import com.kodosi.mobile.runtime.RuntimeJson
import com.kodosi.mobile.runtime.SentCommands
import com.kodosi.mobile.runtime.event
import com.kodosi.mobile.runtime.string
import java.util.Base64
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.asExecutor
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Test

@OptIn(ExperimentalCoroutinesApi::class)
class VideoPipesTest {
    @Test
    fun openingTheOtherCanvasPartCannotHandControlToTheOneBeingClosed() = runTest {
        val sent = SentCommands()
        val pipes = VideoPipes(sent.sink, StandardTestDispatcher(testScheduler).asExecutor())
        val screen = ScreenFeed(pipes, "terminal", this, emptyList())
        val browser = BrowserFeed(pipes, "terminal", this, emptyList())

        fun open(feed: VideoFeed): String {
            feed.resize(800, 500, 1f)
            feed.show(true)
            runCurrent()
            val pipe = sent.last("document.open").string("pipe")
            sent.reply("document.open")
            pipes.receive(event("document.opened", """"pipe":"$pipe""""))
            runCurrent()
            return pipe
        }

        open(screen)
        pipes.choose("terminal", "browser")
        screen.show(false)
        val page = open(browser)
        pipes.choose("terminal", "screen")
        browser.show(false)
        val display = open(screen)
        val claims = sent.commands.filter { it.string("type") == "document.send" }.mapNotNull {
            val bytes = Base64.getDecoder().decode(it.string("data"))
            val message = RuntimeJson.parseToJsonElement(bytes.decodeToString(startIndex = 1)).jsonObject
            if (message.string("type") != "watch") return@mapNotNull null
            assertEquals(JsonPrimitive(true), message["anchors"])
            it.string("pipe").takeIf { message["opened"] == JsonPrimitive(true) }
        }
        browser.close()
        screen.close()
        runCurrent()
        assertEquals(listOf(page, display), claims)
    }

    @Test
    fun aQueuedMessageCannotRestoreThePreviousWindowAfterReopening() = runTest {
        val sent = SentCommands()
        val pipes = VideoPipes(sent.sink, StandardTestDispatcher(testScheduler).asExecutor())
        val feed = BrowserFeed(pipes, "terminal", this, emptyList())
        feed.show(true)
        runCurrent()
        val old = sent.last("document.open").string("pipe")
        sent.reply("document.open")
        pipes.receive(event("document.opened", """"pipe":"$old""""))
        runCurrent()

        feed.show(false)
        feed.show(true)
        pipes.message(old, """{"width":600,"copied":"previous"}""".encodeToByteArray())
        runCurrent()
        sent.reply("document.open")
        feed.close()
        runCurrent()
        assertFalse("width" in feed.window.value)
    }
}
