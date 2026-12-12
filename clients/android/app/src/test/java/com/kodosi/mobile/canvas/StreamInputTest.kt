package com.kodosi.mobile.canvas

import android.app.Activity
import android.view.InputDevice
import android.view.MotionEvent
import android.view.inputmethod.EditorInfo
import androidx.compose.ui.geometry.Offset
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
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment

@RunWith(RobolectricTestRunner::class)
@OptIn(ExperimentalCoroutinesApi::class)
class StreamInputTest {
    @Test
    fun interruptedBrowserGesturesNeverTurnIntoClicks() = interrupted(browser = true)

    @Test
    fun interruptedScreenGesturesReleaseAtTheLastValidPoint() = interrupted(browser = false)

    @Test
    fun lateKeyboardCallbacksCannotInsertTextAfterReconnect() = runTest {
        val sent = SentCommands()
        val pipes = VideoPipes(sent.sink, StandardTestDispatcher(testScheduler).asExecutor())
        val feed = BrowserFeed(pipes, "terminal", this, emptyList())
        val controller = Robolectric.buildActivity(Activity::class.java).setup()
        val activity = controller.get()
        val view = object : StreamInput(activity, feed) {
            override fun placement(): Placement? = null
            override fun move(from: Offset, to: Offset, factor: Float) = Unit
        }
        activity.setContentView(view)
        view.interactive = true
        view.requestFocus()
        feed.show(true)
        runCurrent()
        val pipe = sent.last("document.open").string("pipe")
        sent.reply("document.open")
        pipes.receive(event("document.opened", """"pipe":"$pipe""""))
        runCurrent()
        val before = view.onCreateInputConnection(EditorInfo())
        assertTrue(before.setComposingText("before", 1))
        view.interactive = false
        view.interactive = true
        before.finishComposingText()
        val paused = view.onCreateInputConnection(EditorInfo())
        assertTrue(paused.setComposingText("paused", 1))
        view.onWindowFocusChanged(false)
        view.onWindowFocusChanged(true)
        paused.finishComposingText()
        val replaced = view.onCreateInputConnection(EditorInfo())
        val closed = view.onCreateInputConnection(EditorInfo())
        replaced.commitText("old", 1)
        closed.closeConnection()
        closed.commitText("closed", 1)
        val current = view.onCreateInputConnection(EditorInfo())
        assertTrue(current.setComposingText("live", 1))
        assertTrue(current.finishComposingText())
        current.finishComposingText()
        runCurrent()
        val texts = inputs(sent).map { it.string("text") }
        controller.pause().stop().destroy()
        feed.close()
        runCurrent()
        assertEquals(listOf("live"), texts)
    }

    private fun interrupted(browser: Boolean) = runTest {
        val sent = SentCommands()
        val pipes = VideoPipes(sent.sink, StandardTestDispatcher(testScheduler).asExecutor())
        val feed = if (browser) {
            BrowserFeed(pipes, "terminal", this, emptyList())
        } else {
            ScreenFeed(pipes, "terminal", this, emptyList())
        }
        val view = object : StreamInput(RuntimeEnvironment.getApplication(), feed) {
            override fun placement() = Placement(100f, 50f, FrameRegion(0f, 0f, 100f, 50f))
            override fun move(from: Offset, to: Offset, factor: Float) = Unit
        }
        view.layout(0, 0, 100, 100)
        feed.show(true)
        runCurrent()
        val pipe = sent.last("document.open").string("pipe")
        sent.reply("document.open")
        pipes.receive(event("document.opened", """"pipe":"$pipe""""))
        runCurrent()

        fun mouse(action: Int, x: Float, y: Float = 45f) {
            val pointer = MotionEvent.PointerProperties().apply { toolType = MotionEvent.TOOL_TYPE_MOUSE }
            val at = MotionEvent.PointerCoords().also {
                it.x = x
                it.y = y
            }
            val buttons = if (action == MotionEvent.ACTION_DOWN) MotionEvent.BUTTON_PRIMARY else 0
            val input = MotionEvent.obtain(
                0, 10, action, 1, arrayOf(pointer), arrayOf(at), 0, buttons, 1f, 1f, 0, 0, InputDevice.SOURCE_MOUSE, 0
            )
            try {
                view.onTouchEvent(input)
            } finally {
                input.recycle()
            }
        }

        mouse(MotionEvent.ACTION_DOWN, 12f)
        view.interactive = true
        mouse(MotionEvent.ACTION_UP, 12f)
        mouse(MotionEvent.ACTION_DOWN, 10f, 2f)
        mouse(MotionEvent.ACTION_MOVE, 21f)
        mouse(MotionEvent.ACTION_UP, 20f)
        for (reason in listOf("cancel", "window", "resting")) {
            mouse(MotionEvent.ACTION_DOWN, 12f)
            mouse(MotionEvent.ACTION_MOVE, 34f)
            when (reason) {
                "cancel" -> mouse(MotionEvent.ACTION_CANCEL, 90f)
                "window" -> view.onWindowFocusChanged(false)
                "resting" -> view.interactive = false
            }
            view.interactive = true
            mouse(MotionEvent.ACTION_UP, 53f)
        }
        mouse(MotionEvent.ACTION_DOWN, 12f)
        mouse(MotionEvent.ACTION_UP, 14f)
        runCurrent()
        val inputs = inputs(sent)
        val interrupted = listOf("press", "move", if (browser) "cancelInput" else "release")
        assertEquals(
            interrupted + interrupted + interrupted + listOf("press", "release"),
            inputs.map { if (it.string("kind") == "mouse") it.string("action") else it.string("kind") }
        )
        if (!browser) {
            for (i in listOf(2, 5, 8)) {
                assertEquals(34f, inputs[i].string("x").toFloat())
                assertEquals(20f, inputs[i].string("y").toFloat())
            }
        }
        feed.close()
        runCurrent()
    }

    private fun inputs(sent: SentCommands) = sent.commands.filter { it.string("type") == "document.send" }.mapNotNull {
        val bytes = Base64.getDecoder().decode(it.string("data"))
        RuntimeJson.parseToJsonElement(bytes.decodeToString(startIndex = 1)).jsonObject["input"]?.jsonObject
    }
}
