package com.kodosi.mobile.canvas

import android.graphics.SurfaceTexture
import android.view.Surface
import com.kodosi.mobile.runtime.SentCommands
import com.kodosi.mobile.runtime.event
import com.kodosi.mobile.runtime.string
import java.nio.ByteBuffer
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.asExecutor
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@OptIn(ExperimentalCoroutinesApi::class)
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35])
class VideoSurfaceTest {
    @Test
    fun aLatePreviewCannotUndoATrimOrOverwriteANewerCopy() = runTest {
        val pipes = VideoPipes(SentCommands().sink, StandardTestDispatcher(testScheduler).asExecutor())
        val feed = BrowserFeed(pipes, "terminal", this, emptyList())
        val old = checkNotNull(feed.beginStill(800, 500))
        assertNull(feed.beginStill(800, 500))
        feed.freeStill()
        assertFalse(old.isRecycled)
        val current = checkNotNull(feed.beginStill(500, 800))
        feed.finishStill(old, true)
        assertTrue(old.isRecycled)
        assertNull(feed.still.value)
        feed.finishStill(current, true)
        assertSame(current, feed.still.value)
        feed.freeStill()
        feed.close()
        runCurrent()
    }

    @Test
    fun destroyingThePreviousSurfaceDoesNotDetachTheReplacement() = runTest {
        val sent = SentCommands()
        val pipes = VideoPipes(sent.sink, StandardTestDispatcher(testScheduler).asExecutor())
        val feed = BrowserFeed(pipes, "terminal", this, emptyList())
        val firstTexture = SurfaceTexture(1)
        val nextTexture = SurfaceTexture(2)
        val first = Surface(firstTexture)
        val next = Surface(nextTexture)
        try {
            feed.surface(first, 800, 500, 1f)
            feed.show(true)
            runCurrent()
            val pipe = sent.last("document.open").string("pipe")
            sent.reply("document.open")
            pipes.receive(event("document.opened", """"pipe":"$pipe""""))
            runCurrent()

            // A newly attached decoder asks for a keyframe. A detached view ignores the delta.
            fun delta() = pipes.frame(pipe, VideoCodec.H264.wire, false, null, ByteBuffer.allocate(4))
            assertFalse(delta())
            feed.surface(next, 500, 800, 1f)
            feed.detachAsync(first)
            runCurrent()
            assertFalse(delta())
            pipes.receive(event("document.lost", """"pipe":"$pipe""""))
            runCurrent()
            assertTrue(delta())
            pipes.receive(event("document.opened", """"pipe":"$pipe""""))
            runCurrent()
            assertFalse(delta())
            feed.detachAsync(next)
            runCurrent()
            assertTrue(delta())
        } finally {
            feed.close()
            runCurrent()
            first.release()
            next.release()
            firstTexture.release()
            nextTexture.release()
        }
    }
}
