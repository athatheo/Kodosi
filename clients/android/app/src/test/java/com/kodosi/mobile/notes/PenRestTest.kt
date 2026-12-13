package com.kodosi.mobile.notes

import android.app.Application
import android.os.Handler
import android.os.Looper
import java.util.concurrent.TimeUnit
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.LooperMode

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], application = Application::class)
@LooperMode(LooperMode.Mode.PAUSED)
class PenRestTest {
    private val main = Looper.getMainLooper()
    private var dry = false
    private var pauses = 0
    private val rest = PenRest(Handler(main), { dry }) { pauses++ }

    private fun advance(ms: Long) = shadowOf(main).idleFor(ms, TimeUnit.MILLISECONDS)

    @Test
    fun oldPageAcknowledgementCannotPauseANewStroke() {
        rest.after(1000)
        advance(1000)
        assertEquals(0, pauses)
        rest.after(1000)
        dry = true
        rest.check()
        advance(999)
        assertEquals(0, pauses)
        advance(1)
        assertEquals(1, pauses)
    }

    @Test
    fun delaysHandoffUntilTheLastStrokeIsVisible() {
        rest.after(200)
        advance(500)
        assertEquals(0, pauses)
        dry = true
        rest.check()
        rest.check()
        assertEquals(1, pauses)
    }

    @Test
    fun movesExtendIdleButLeavingShortensItAndDetachCancelsIt() {
        dry = true
        repeat(240) {
            rest.after(1000)
            advance(8)
        }
        assertEquals(0, pauses)
        rest.after(200)
        advance(200)
        assertEquals(1, pauses)
        rest.after(1000)
        rest.cancel()
        advance(2000)
        assertEquals(1, pauses)
    }
}
