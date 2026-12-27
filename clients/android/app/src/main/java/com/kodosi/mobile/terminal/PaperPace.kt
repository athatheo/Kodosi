package com.kodosi.mobile.terminal

import android.os.SystemClock
import android.view.View
import java.util.concurrent.atomic.AtomicBoolean

/** Draw complete updates on e-paper. Draw on every keypress and a few times a second otherwise. */
internal class PaperPace(private val view: View, private val holdLeft: () -> Long, private val draw: () -> Unit) {
    private val asked = AtomicBoolean()
    private var typedAt = 0L
    private var drawnAt = 0L
    private val look = Runnable {
        asked.set(false)
        plan()
    }
    private val drawing = object : Runnable {
        override fun run() {
            val left = holdLeft()
            if (left > 0) {
                view.postDelayed(this, left)
                return
            }
            drawnAt = SystemClock.uptimeMillis()
            draw()
        }
    }

    /** The person typed, and what comes back shows without a wait. */
    fun typed() {
        typedAt = SystemClock.uptimeMillis()
    }

    /** The terminal has something new. Any thread may say so. */
    fun ask() {
        if (asked.compareAndSet(false, true) && !view.post(look)) asked.set(false)
    }

    private fun plan() {
        view.removeCallbacks(drawing)
        val now = SystemClock.uptimeMillis()
        if (now - typedAt < ECHO_MILLIS) {
            drawing.run()
        } else {
            view.postDelayed(drawing, (drawnAt + OUTPUT_MILLIS - now).coerceAtLeast(0))
        }
    }

    fun stop() {
        view.removeCallbacks(look)
        view.removeCallbacks(drawing)
        asked.set(false)
    }

    private companion object {
        const val ECHO_MILLIS = 300L
        const val OUTPUT_MILLIS = 333L
    }
}
