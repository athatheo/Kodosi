package com.kodosi.mobile.notes

import android.view.MotionEvent
import androidx.input.motionprediction.MotionEventPredictor

// The platform predictor needs a complete gesture. A palm can already be on
// the page when the pen arrives, or stay down after the pen leaves.
internal class PenPrediction(private val create: () -> MotionEventPredictor) {
    private var predictor: MotionEventPredictor? = create()
    private var pointer = MotionEvent.INVALID_POINTER_ID

    fun cancel() {
        pointer = MotionEvent.INVALID_POINTER_ID
        predictor = null
    }

    fun record(event: MotionEvent): MotionEvent? {
        val action = event.actionMasked
        if (action == MotionEvent.ACTION_DOWN) {
            if (pointer != MotionEvent.INVALID_POINTER_ID || predictor == null) predictor = create()
            pointer = event.getPointerId(0)
        }
        if (pointer == MotionEvent.INVALID_POINTER_ID) return null
        if (event.pointerCount != 1 || event.getPointerId(0) != pointer) {
            cancel()
            return null
        }
        val current = predictor ?: return null
        return try {
            current.record(event)
            if (action == MotionEvent.ACTION_UP || action == MotionEvent.ACTION_CANCEL) {
                pointer = MotionEvent.INVALID_POINTER_ID
            }
            if (action == MotionEvent.ACTION_MOVE) current.predict() else null
        } catch (_: IllegalArgumentException) {
            // A device or input source changed. Keep drawing the real samples.
            cancel()
            null
        }
    }
}
