package com.kodosi.mobile.notes

import android.os.Handler
import android.os.SystemClock

// Fast pen can return the panel to the page only when both the pen is idle
// and the page has displayed every completed stroke.
internal class PenRest(private val handler: Handler, private val dry: () -> Boolean, private val pause: () -> Unit) :
    Runnable {
    private var due = 0L

    fun after(delay: Long) {
        val now = SystemClock.uptimeMillis()
        val next = now + delay
        // A move usually extends the deadline. Let the queued check reschedule
        // itself instead of scanning the UI message queue on every sample.
        if (due <= now || next < due) {
            cancel()
            handler.postAtTime(this, next)
        }
        due = next
    }

    override fun run() {
        if (due > SystemClock.uptimeMillis()) handler.postAtTime(this, due) else check()
    }

    fun check() {
        if (due != 0L && due <= SystemClock.uptimeMillis() && dry()) {
            cancel()
            pause()
        }
    }

    fun cancel() {
        if (due != 0L) handler.removeCallbacks(this)
        due = 0
    }
}
