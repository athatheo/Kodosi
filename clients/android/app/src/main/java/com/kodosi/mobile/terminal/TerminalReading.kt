package com.kodosi.mobile.terminal

import java.util.concurrent.Executors

/** Read one terminal frame at a time on a dedicated thread. Keep pace with rendering. */
internal class TerminalReading(
    private val kernel: TerminalKernel,
    private val holding: Boolean,
    private val clipboard: (ByteArray) -> Unit,
    private val fresh: () -> Unit
) : Runnable {
    private var asked = false
    private var busy = false
    private var undrawn = false
    private var ended = false

    @Volatile
    var frame = kernel.claim(this)
        private set

    fun ask() {
        synchronized(this) {
            asked = true
            if (busy || undrawn || ended) return
            busy = true
        }
        FRAMES.execute(this)
    }

    fun drawing(): TerminalFrame? {
        val next: Boolean
        val drawn = synchronized(this) {
            undrawn = false
            next = asked && !busy
            if (next) busy = true
            frame
        }
        if (next) FRAMES.execute(this)
        return drawn
    }

    fun end() {
        synchronized(this) { ended = true }
        kernel.release(this)
    }

    override fun run() {
        var again = true
        while (again) {
            synchronized(this) { asked = false }
            val read = kernel.frame(this, holding)
            val isFresh = synchronized(this) {
                if (ended) return
                val isFresh = read !== frame
                if (isFresh) {
                    frame = read
                    undrawn = read != null
                }
                again = !isFresh && asked
                busy = again
                isFresh
            }
            kernel.clipboard(this)?.let(clipboard)
            if (isFresh) fresh()
        }
    }

    private companion object {
        val FRAMES = Executors.newSingleThreadExecutor { Thread(it, "Kodosi terminal frames") }
    }
}
