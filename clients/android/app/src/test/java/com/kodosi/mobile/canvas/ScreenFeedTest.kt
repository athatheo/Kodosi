package com.kodosi.mobile.canvas

import androidx.compose.ui.geometry.Offset
import com.kodosi.mobile.runtime.RuntimeJson
import com.kodosi.mobile.runtime.SentCommands
import com.kodosi.mobile.runtime.event
import com.kodosi.mobile.runtime.string
import java.util.Base64
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.asExecutor
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.advanceUntilIdle
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

@OptIn(ExperimentalCoroutinesApi::class)
class ScreenFeedTest {
    @Test
    fun onlyADeliberateGestureCanReclaimControlAfterAnotherDeviceTakesOver() = runTest {
        val sent = SentCommands()
        val pipes =
            VideoPipes(sent.sink, StandardTestDispatcher(testScheduler).asExecutor(), time = testScheduler.timeSource)
        val feed = ScreenFeed(pipes, "terminal", this, emptyList())
        feed.resize(800, 500, 1f)
        feed.show(true)
        runCurrent()
        val pipe = sent.last("document.open").string("pipe")
        sent.reply("document.open")
        pipes.receive(event("document.opened", """"pipe":"$pipe""""))
        runCurrent()

        fun handover(control: Boolean) {
            val message = """{"source":{"kind":"display","id":1},"width":1600,"height":1000,"control":$control}"""
            pipes.message(pipe, message.encodeToByteArray())
            runCurrent()
        }

        fun looks() = sent.commands.filter { it.string("type") == "document.send" }.map {
            val bytes = Base64.getDecoder().decode(it.string("data"))
            RuntimeJson.parseToJsonElement(bytes.decodeToString(startIndex = 1)).jsonObject
        }.filter { it.string("type") == "look" }.map { it.string("claim") }

        handover(true)
        val center = Offset(400f, 250f)
        feed.move(center, center, 2f, 800f, 500f)
        runCurrent()
        feed.move(center, center + Offset(20f, 0f), 1f, 800f, 500f)
        runCurrent()
        repeat(60) {
            feed.trackpadPoint(Offset(10f, 0f), 800f, 500f)
            runCurrent()
        }
        assertTrue(checkNotNull(feed.placement(800f, 500f)).look.x > 400f)
        assertEquals(listOf("false"), looks())
        advanceUntilIdle()
        assertEquals(listOf("false", "false"), looks())
        feed.trackpadPoint(Offset(50f, 0f), 800f, 500f)
        runCurrent()
        handover(false)
        val localZoom = feed.zoom.value
        feed.trackpadPoint(Offset(-1000f, 0f), 800f, 500f)
        assertEquals(localZoom, feed.zoom.value)
        feed.resize(500, 800, 1f)
        advanceUntilIdle()
        assertFalse(feed.control.value)
        assertEquals(listOf("false", "false"), looks())

        feed.showWhole()
        runCurrent()
        assertTrue(feed.control.value)
        assertEquals(listOf("false", "false", "true"), looks())
        handover(false)
        assertFalse(feed.control.value)
        feed.close()
        runCurrent()
    }
}
