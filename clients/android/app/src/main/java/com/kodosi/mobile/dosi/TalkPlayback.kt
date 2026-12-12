package com.kodosi.mobile.dosi

import java.util.concurrent.locks.ReentrantLock
import kotlin.concurrent.withLock

internal class TalkPlayback {
    data class Sounded(val sentence: Long, val ended: Boolean)

    private class Sentence(val id: Long, val from: Long) {
        var to: Long? = null
        var started = false
    }

    private val lock = ReentrantLock()
    private val work = lock.newCondition()
    private var wave = 0L
    private var hushed = false
    private var closed = false
    private val waiting = ArrayDeque<FloatArray>()
    private val sentences = ArrayDeque<Sentence>()

    private var given = 0L

    fun sound(wave: Long, sentence: Long, samples: FloatArray) {
        lock.withLock {
            if (closed || wave != this.wave || samples.isEmpty()) return
            val last = sentences.lastOrNull()
            if (last == null || last.id != sentence || last.to != null) sentences.addLast(Sentence(sentence, given))
            waiting.addLast(samples)
            given += samples.size
            work.signal()
        }
    }

    fun ended(wave: Long, sentence: Long) {
        lock.withLock {
            if (closed || wave != this.wave) return
            val last = sentences.lastOrNull()
            if (last == null || last.id != sentence || last.to != null) sentences.addLast(Sentence(sentence, given))
            sentences.last().to = given
            work.signal()
        }
    }

    fun hush(wave: Long) {
        lock.withLock {
            if (closed || wave <= this.wave) return
            this.wave = wave
            hushed = true
            clear()
        }
    }

    fun close() {
        lock.withLock {
            closed = true
            hushed = false
            clear()
        }
    }

    private fun clear() {
        waiting.clear()
        sentences.clear()
        given = 0
        work.signal()
    }

    fun awaitWork() {
        lock.withLock {
            while (!closed && !hushed && waiting.isEmpty() && sentences.isEmpty()) work.await()
        }
    }

    fun takeHush(): Boolean = lock.withLock { hushed.also { hushed = false } }

    fun next(): FloatArray? = lock.withLock { if (hushed) null else waiting.removeFirstOrNull() }

    fun played(samples: Long): List<Sounded> {
        lock.withLock {
            if (hushed || sentences.isEmpty()) return emptyList()
            val sounded = mutableListOf<Sounded>()
            while (true) {
                val sentence = sentences.firstOrNull() ?: break
                val to = sentence.to
                if (!sentence.started && (samples > sentence.from || (to != null && samples >= to))) {
                    sentence.started = true
                    sounded += Sounded(sentence.id, ended = false)
                }
                if (!sentence.started || to == null || samples < to) break
                sounded += Sounded(sentence.id, ended = true)
                sentences.removeFirst()
            }
            return sounded
        }
    }
}
