package com.kodosi.mobile.canvas

import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.runtime.flag
import com.kodosi.mobile.runtime.string
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.serialization.json.JsonObject

/** Android pauses the video watch while its document picker is on top.
 * Confirm the same request on return before copying any selected file. */
internal class BrowserFiles {
    data class State(
        val connected: Boolean = false,
        val request: JsonObject? = null,
        val pending: JsonObject? = null,
        val answered: Boolean = false
    ) {
        val dialog: JsonObject? get() = if (pending == null && !answered) request else null
    }

    val state: StateFlow<State>
        field = MutableStateFlow(State())

    fun disconnected() = state.update { State(pending = it.pending) }

    fun received(request: JsonObject?) = state.update {
        if (it.connected && it.request == request) return@update it
        State(connected = true, request = request, pending = it.pending)
    }

    fun watch(message: JsonObject): JsonObject {
        val id = state.value.pending?.string("id") ?: return message
        return JsonObject(message + fields("chooser" to id))
    }

    fun begin(request: JsonObject): Boolean {
        val before = state.value
        return before.dialog == request && state.compareAndSet(before, before.copy(pending = request))
    }

    fun cancel(request: JsonObject, send: (JsonObject) -> Unit) = answer(request, emptyList(), send)

    suspend fun <T> finish(files: List<T>, send: (JsonObject) -> Unit, upload: suspend (T) -> String?) {
        val request = state.value.pending ?: return
        try {
            val confirmed = withTimeoutOrNull(15_000) { state.first { it.connected } } ?: return
            if (confirmed.request != request) return
            val keys = mutableListOf<String>()
            for (file in if (request.flag("several")) files else files.take(1)) {
                if (state.value.request != request) return
                val key = upload(file) ?: return cancel(request, send)
                keys.add(key)
            }
            answer(request, keys, send)
        } finally {
            state.update { it.copy(pending = null) }
        }
    }

    private fun answer(request: JsonObject, keys: List<String>, send: (JsonObject) -> Unit) {
        val before = state.value
        // Repeated window updates while the answer travels must not reopen the dialog.
        if (before.request != request || before.answered) return
        if (!state.compareAndSet(before, before.copy(answered = true))) return
        send(fields("kind" to "files", "chooser" to request.string("id"), "paths" to keys))
    }
}
