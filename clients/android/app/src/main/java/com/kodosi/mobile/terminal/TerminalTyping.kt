package com.kodosi.mobile.terminal

import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.clearText
import androidx.compose.foundation.text.input.delete
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import java.util.concurrent.atomic.AtomicReference
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch

/** What the person typed while the terminal was away. It goes in only after they looked at it. */
// This isn't a composer draft. Even ordinary terminal text can be a password.
internal class InterruptedTyping {
    val words = TextFieldState()
    var reviewing by mutableStateOf(false)
    var pasting by mutableStateOf(false)
    private var ended = false

    fun add(text: String?, backspace: Boolean) {
        if (ended || reviewing || pasting) return
        val before = words.text
        when {
            backspace && before.isNotEmpty() -> words.edit {
                delete(Character.offsetByCodePoints(before, before.length, -1), before.length)
            }

            // Keep separate commands apart. Do not reconstruct a control sequence.
            text == null -> ended = before.isNotEmpty()

            text.length > LIMIT - before.length || !plainLine(text) -> {
                words.clearText()
                ended = true
            }

            else -> words.edit { append(text) }
        }
    }

    companion object {
        private const val LIMIT = 4096

        fun plainLine(text: CharSequence) = text.length <= LIMIT &&
            text.none { it.isISOControl() || it == '\u2028' || it == '\u2029' }
    }
}

/** One link to the session, as what is typed needs it. */
internal interface TypingLink {
    /** Waits until the terminal shows what the session has. False when the link ended before. */
    suspend fun ready(): Boolean

    /** The person still looks at the terminal of this link. */
    fun takesKeys(): Boolean

    /** False when the bytes do not go in. */
    fun input(bytes: ByteArray): Boolean
}

/** All that is typed in one terminal, on one ordered way to the session. */
internal class TerminalTyping(scope: CoroutineScope) {
    private class Typed(
        val bytes: ByteArray,
        val link: TypingLink,
        val run: Long,
        val accepted: CompletableDeferred<Boolean>?
    )

    val interrupted: StateFlow<InterruptedTyping?>
        field = MutableStateFlow<InterruptedTyping?>(null)

    private val queue = Channel<Typed>(CAPACITY)
    private val lastKey = AtomicReference<Typed?>()

    /** Counts the runs of keys. What is left of one that ended does not go in. */
    @Volatile
    private var run = 0L

    init {
        scope.launch(Dispatchers.Default) {
            for (typed in queue) {
                val accepted = deliver(typed)
                if (accepted) lastKey.compareAndSet(typed, null)
                typed.accepted?.complete(accepted)
            }
        }
    }

    /** False when too much waits already. */
    fun put(bytes: ByteArray, link: TypingLink, key: Boolean, accepted: CompletableDeferred<Boolean>?): Boolean {
        val typed = Typed(bytes, link, run, accepted)
        if (key) lastKey.set(typed)
        return queue.trySend(typed).isSuccess
    }

    private suspend fun deliver(typed: Typed): Boolean {
        val link = typed.link
        return link.ready() && run == typed.run && link.takesKeys() && link.input(typed.bytes)
    }

    /** A long loss or a change of focus ends a run of keys, also on the same link. */
    fun end() {
        run++
        // An in-flight key might already have reached the host. Stop the suffix and omit that key from the retry.
        if (lastKey.getAndSet(null) != null) pause()
        interrupted.value?.reviewing = false
    }

    fun pause(): InterruptedTyping = interrupted.value ?: InterruptedTyping().also { interrupted.value = it }

    /** The person is done with the words that waited, and types on. False when they are no longer the ones that wait. */
    fun resume(held: InterruptedTyping): Boolean {
        if (held !== interrupted.value || held.pasting) return false
        held.reviewing = false
        held.words.clearText()
        interrupted.value = null
        return true
    }

    /** Clear unsent text when the person leaves this terminal. */
    fun forgetWords() {
        val held = interrupted.value ?: return
        held.reviewing = false
        if (held.words.text.isEmpty() && !held.pasting) return
        held.words.clearText()
        interrupted.value = InterruptedTyping()
    }

    fun close() {
        interrupted.value = null
        queue.close()
    }

    private companion object {
        const val CAPACITY = 256
    }
}
