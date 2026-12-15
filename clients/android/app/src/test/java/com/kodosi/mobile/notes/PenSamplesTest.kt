package com.kodosi.mobile.notes

import android.app.Application
import android.view.MotionEvent
import com.onyx.android.sdk.data.note.TouchPoint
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
    private val spec = PenSpec(7, 0, 3.0, 1.0, 2f, InkTool.PEN, handwriting = false)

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
        pen.take(motion(MotionEvent.ACTION_DOWN, 10.04f, 20.02f))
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
        assertEquals(listOf("up(7, 502,1001,500,700,1300,500,900,1700,1000,1200,2000,500)", "hide"), events)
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
    fun fixedWidthPanelInkKeepsFineCoordinatesAndDoesNotGainWeightFromPressure() {
        val dot = TouchPoint(42.06f, 68.04f, 2048f, 0f, 1L)
        val repeated = TouchPoint(42.06f, 68.04f, 2048f, 0f, 2L)
        val invalid = TouchPoint(Float.NaN, 80f, 1234f, 0f, 3L)
        val tip = TouchPoint(62f, 84f, 4095f, 0f, 4L)
        val points = listOf(dot, repeated, invalid)
        val tap = BooxStroke(points, 2f)
        assertEquals("2103,3402,0", tap.samples)
        assertTrue(tap.bounds.contains(42, 68))
        val stroke = BooxStroke(points + tip, 2f)
        assertEquals("2103,3402,0,3100,4200,0", stroke.samples)
        assertTrue(stroke.bounds.contains(62, 84))
    }

    @Test
    fun panelPenKeepsPressureVariationWithinTheWidthOfTheLiveBrush() {
        val light = TouchPoint(42f, 68f, 1024f, 0f, 1L)
        val firm = TouchPoint(62f, 84f, 4095f, 0f, 2L)
        val stroke = BooxStroke(listOf(light, firm), 2f, maxPressure = 4095f)
        assertEquals("2100,3400,125,3100,4200,500", stroke.samples)
    }

    private fun pageTool(tool: String, color: Int, width: Int) = checkNotNull(
        InkState.of(
            """{"areas":[[0,0,600,900]],"holes":[],"scale":2,"unit":0.6,
                "width":$width,"tool":"$tool","color":$color}"""
        )
    )

    @Test
    fun highlighterKeepsPageOpacityAndIgnoresForceEvenWhenAndroidTakesTheStroke() {
        val ink = pageTool("marker", 0x73ffd400, 26)
        assertEquals(0x73ffd400, ink.color)
        val marker = PenSamples(PenSpec(8, ink.color, ink.width, ink.unit, ink.scale, ink.tool, handwriting = true), 0)
        marker.take(motion(MotionEvent.ACTION_DOWN, 11f, 40f))
        marker.take(motion(MotionEvent.ACTION_MOVE, 26f, 41f).apply { addBatch(25, 35f, 42f, 1f, 1f, 0) })
        marker.take(motion(MotionEvent.ACTION_UP, 38f, 43f))
        marker.finish { _, points, _, _ ->
            assertEquals(listOf(11.0, 26.0, 35.0, 38.0), points.map { it.x })
            assertTrue(points.all { it.p == 0.0 })
        }
    }

    @Test
    fun lineIgnoresDragHistoryAndSavesTheActualLiftEvenBeforeRendering() {
        val ink = pageTool("line", 0xff000000.toInt(), 4)
        assertTrue(ink.androidInk)
        val line = PenSamples(PenSpec(8, ink.color, ink.width, ink.unit, ink.scale, ink.tool, handwriting = true), 0)
        line.take(motion(MotionEvent.ACTION_DOWN, 10.25f, 40.5f))
        line.take(motion(MotionEvent.ACTION_MOVE, 12f, 400f).apply { addBatch(25, 26f, 1f, 1f, 1f, 0) })
        line.take(motion(MotionEvent.ACTION_UP, 70.5f, 45.75f))
        line.finish { _, points, straight, _ ->
            assertTrue(straight)
            assertEquals(listOf(PenPoint(10.25, 40.5, 0.0), PenPoint(70.5, 45.75, 0.0)), points)
        }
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
