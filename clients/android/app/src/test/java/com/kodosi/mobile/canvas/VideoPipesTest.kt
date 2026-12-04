package com.kodosi.mobile.canvas

import android.app.Application
import android.graphics.SurfaceTexture
import android.net.wifi.WifiManager
import android.view.Surface
import com.kodosi.mobile.runtime.RuntimeEvent
import com.kodosi.mobile.runtime.SentCommands
import com.kodosi.mobile.runtime.VideoRuntime
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.runtime.string
import java.nio.ByteBuffer
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.asExecutor
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.advanceUntilIdle
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.test.testTimeSource
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

@OptIn(ExperimentalCoroutinesApi::class)
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], application = Application::class)
class VideoPipesTest {
    @Test
    fun wifiWakesForPicturesAndInputAndSleepsAfterAQuietSpellOrOnceTheFeedHides() = runTest {
        val application = RuntimeEnvironment.getApplication()
        val wifi = shadowOf(application.getSystemService(WifiManager::class.java))
        val sent = SentCommands()
        val pipes = VideoPipes(
            sent.sink,
            UnconfinedTestDispatcher(testScheduler).asExecutor(),
            StreamingWifi(application),
            time = testTimeSource
        )
        val feed = BrowserFeed(pipes, "terminal", backgroundScope, VideoCodec.decodable)
        val texture = SurfaceTexture(false)
        val surface = Surface(texture)
        feed.surface(surface, 1080, 1740, 3f)
        try {
            var pipe = open(pipes, feed, sent)
            assertEquals(0, wifi.activeLockCount)
            repeat(20) {
                picture(pipes, pipe)
                advanceTimeBy(1.seconds)
            }
            assertEquals(1, wifi.activeLockCount)
            advanceUntilIdle()
            assertEquals(0, wifi.activeLockCount)
            feed.input(fields("kind" to "text", "text" to "a"))
            assertEquals(1, wifi.activeLockCount)
            advanceUntilIdle()
            assertEquals(0, wifi.activeLockCount)

            picture(pipes, pipe)
            assertEquals(1, wifi.activeLockCount)
            feed.show(false)
            assertEquals(0, wifi.activeLockCount)

            pipe = open(pipes, feed, sent)
            picture(pipes, pipe)
            assertEquals(1, wifi.activeLockCount)
        } finally {
            feed.close()
            surface.release()
            texture.release()
        }
    }

    @Test
    fun aFeedWatchesEachPipeThatItOpensAsksForAKeyframeOnANewSurfaceAndLetsGoOfThePipeBeforeItCloses() = runTest {
        val sent = SentCommands()
        val pipes = VideoPipes(sent.sink, UnconfinedTestDispatcher(testScheduler).asExecutor())
        val runtime = Watches()
        pipes.runtime = runtime
        val feed = BrowserFeed(pipes, "terminal", backgroundScope, VideoCodec.decodable)
        val texture = SurfaceTexture(false)
        val surface = Surface(texture)
        try {
            feed.show(true)
            val pipe = sent.last("document.open").string("pipe")
            assertEquals(emptyList<String>(), runtime.calls)
            sent.reply("document.open")
            assertEquals(listOf("watch $pipe"), runtime.calls)

            feed.surface(surface, 1080, 1740, 3f)
            assertEquals("restart $pipe", runtime.calls.last())

            runtime.calls.clear()
            pipes.renewPipes()
            assertEquals(listOf("unwatch $pipe", "watch $pipe"), runtime.calls)
            assertEquals(listOf("document.close", "document.open"), sent.types.takeLast(2))

            feed.show(false)
            assertEquals("unwatch $pipe", runtime.calls.last())
            assertEquals(pipe, sent.last("document.close").string("pipe"))
        } finally {
            feed.close()
            surface.release()
            texture.release()
        }
    }

    private class Watches : VideoRuntime {
        val calls = mutableListOf<String>()

        override fun watchVideo(pipe: String) {
            calls += "watch $pipe"
        }

        override fun restartVideo(pipe: String) {
            calls += "restart $pipe"
        }

        override fun unwatchVideo(pipe: String) {
            calls += "unwatch $pipe"
        }
    }

    private fun open(pipes: VideoPipes, feed: VideoFeed, sent: SentCommands): String {
        feed.show(true)
        val pipe = sent.last("document.open").string("pipe")
        sent.reply("document.open")
        pipes.receive(RuntimeEvent.parse(event("document.opened", """"pipe":"$pipe"""")))
        return pipe
    }

    private fun picture(pipes: VideoPipes, pipe: String) {
        pipes.frame(pipe, VideoCodec.H264.wire, key = false, region = null, ByteBuffer.wrap(byteArrayOf(0, 0, 1, 0x21)))
    }

    private fun event(type: String, fields: String) =
        """{"type":"$type","accountUserId":null,"accountEpoch":0,$fields}""".encodeToByteArray()
}
