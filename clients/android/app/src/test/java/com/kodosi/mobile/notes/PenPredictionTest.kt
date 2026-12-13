package com.kodosi.mobile.notes

import android.app.Application
import android.view.MotionEvent
import androidx.input.motionprediction.MotionEventPredictor
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], application = Application::class)
class PenPredictionTest {
    private val inputs = mutableListOf<MutableList<Int>>()
    private var rejected = false
    private var predictions = 0
    private val pen = PenPrediction {
        val actions = mutableListOf<Int>()
        inputs.add(actions)
        object : MotionEventPredictor {
            override fun record(event: MotionEvent) {
                require(!rejected)
                actions.add(event.actionMasked)
            }

            override fun predict(): MotionEvent? {
                predictions++
                return null
            }
        }
    }

    private fun send(action: Int, vararg pointers: Int) {
        val properties = Array(pointers.size) { i ->
            MotionEvent.PointerProperties().apply {
                id = pointers[i]
                toolType = if (id == 0) MotionEvent.TOOL_TYPE_FINGER else MotionEvent.TOOL_TYPE_STYLUS
            }
        }
        val coords = Array(pointers.size) { MotionEvent.PointerCoords() }
        val event = MotionEvent.obtain(1, 2, action, pointers.size, properties, coords, 0, 0, 1f, 1f, 0, 0, 0, 0)
        try {
            assertNull(pen.record(event))
        } finally {
            event.recycle()
        }
    }

    @Test
    fun endsEachStrokeAndOnlyPredictsMoves() {
        val stroke = listOf(MotionEvent.ACTION_DOWN, MotionEvent.ACTION_MOVE, MotionEvent.ACTION_UP)
        stroke.forEach { send(it, 1) }
        send(MotionEvent.ACTION_DOWN, 7)
        send(MotionEvent.ACTION_CANCEL, 7)
        send(MotionEvent.ACTION_MOVE, 7)
        assertEquals(listOf(stroke + MotionEvent.ACTION_DOWN + MotionEvent.ACTION_CANCEL), inputs)
        assertEquals(1, predictions)
    }

    @Test
    fun palmBeforeOrDuringAStrokeNeverLeavesAStalePointer() {
        val second = MotionEvent.ACTION_POINTER_DOWN or (1 shl MotionEvent.ACTION_POINTER_INDEX_SHIFT)
        send(second, 0, 1)
        send(MotionEvent.ACTION_MOVE, 1)
        send(MotionEvent.ACTION_DOWN, 1)
        send(second, 1, 0)
        send(MotionEvent.ACTION_MOVE, 1)
        send(MotionEvent.ACTION_UP, 1)
        send(MotionEvent.ACTION_DOWN, 3)
        send(MotionEvent.ACTION_MOVE, 3)
        assertEquals(
            listOf(listOf(MotionEvent.ACTION_DOWN), listOf(MotionEvent.ACTION_DOWN, MotionEvent.ACTION_MOVE)),
            inputs
        )
        assertEquals(1, predictions)
    }

    @Test
    fun interruptedAndRejectedStreamsRecoverOnTheNextDown() {
        send(MotionEvent.ACTION_DOWN, 1)
        pen.cancel()
        send(MotionEvent.ACTION_MOVE, 1)
        send(MotionEvent.ACTION_DOWN, 2)
        rejected = true
        send(MotionEvent.ACTION_MOVE, 2)
        rejected = false
        send(MotionEvent.ACTION_MOVE, 2)
        send(MotionEvent.ACTION_DOWN, 3)
        send(MotionEvent.ACTION_MOVE, 3)
        assertEquals(3, inputs.size)
        assertEquals(1, predictions)
    }
}
