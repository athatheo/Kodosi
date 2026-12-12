package com.kodosi.mobile.notes

import android.app.Application
import android.view.MotionEvent
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], application = Application::class)
class PenSamplesTest {
    private val spec = PenSpec(7, 0, 3.0, 1.0, 2f)

    private fun motion(action: Int, x: Float, y: Float) =
        MotionEvent.obtain(10, 20, action, x, y, 0.5f, 1f, 0, 1f, 1f, 1, 0)

    private fun PenSamples.take(event: MotionEvent) {
        record(event)
        event.recycle()
    }

    @Test
    fun penUpCommitsTheFullBatchBeforeHideEvenWithoutARenderCallback() {
        val events = mutableListOf<String>()
        val pen = PenSamples(spec, 0)
        pen.take(motion(MotionEvent.ACTION_DOWN, 10f, 20f))
        pen.take(
            motion(MotionEvent.ACTION_MOVE, 14f, 26f).apply {
                addBatch(25, 18f, 34f, 1.2f, 1f, 0)
            }
        )
        pen.take(motion(MotionEvent.ACTION_UP, 24f, 40f))
        pen.finish { number, points, straight, scale ->
            assertFalse(straight)
            events += "up($number, " + strokeSamples(points, scale) + ")"
        }
        events += "hide"
        assertEquals(listOf("up(7, 5.0,10.0,0.5,7.0,13.0,0.5,9.0,17.0,1.0,12.0,20.0,0.5)", "hide"), events)
    }

    @Test
    fun aStationaryTapMakesOneDotAndIgnoresOtherPointers() {
        val pen = PenSamples(spec, 0)
        pen.take(motion(MotionEvent.ACTION_DOWN, 4f, 9f))
        pen.take(motion(MotionEvent.ACTION_UP, 4f, 9f))
        pen.finish { _, points, _, _ -> assertEquals(listOf(PenPoint(4.0, 9.0, 0.5)), points) }
        val other = PenSamples(spec, 1)
        other.take(motion(MotionEvent.ACTION_MOVE, 80f, 90f))
        other.finish { _, points, _, _ -> assertTrue(points.isEmpty()) }
    }

    @Test
    fun snappedLineKeepsItsPressureButEndsAtTheActualLiftPosition() {
        val pen = PenSamples(spec, 0)
        pen.take(motion(MotionEvent.ACTION_DOWN, 10f, 20f))
        spec.snapped = listOf(PenPoint(10.0, 20.0, 0.7), PenPoint(85.0, 10.0, 0.7))
        pen.take(motion(MotionEvent.ACTION_UP, 100f, 28f))
        pen.finish { _, points, straight, _ ->
            assertTrue(straight)
            assertEquals(listOf(PenPoint(10.0, 20.0, 0.7), PenPoint(100.0, 28.0, 0.7)), points)
        }
    }
}
