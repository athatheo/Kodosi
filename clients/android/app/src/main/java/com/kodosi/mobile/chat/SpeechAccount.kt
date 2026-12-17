package com.kodosi.mobile.chat

import android.content.Context
import android.os.LocaleList
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import com.kodosi.mobile.KodosiApplication
import com.kodosi.mobile.runtime.CommandSink
import com.kodosi.mobile.runtime.Ffi
import com.kodosi.mobile.runtime.RuntimeEvent
import com.kodosi.mobile.runtime.UuidV7
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.runtime.number
import com.kodosi.mobile.runtime.string
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject

internal val Context.speechAccount: SpeechAccount
    get() = (applicationContext as KodosiApplication).model.speech

internal class SpeechAccount(
    private val commands: CommandSink,
    val scope: CoroutineScope,
    val report: (String) -> Unit
) {
    data class State(
        val revision: Long = 0,
        val enabled: Boolean = false,
        val configured: Boolean = false,
        val region: String = "us",
        val voice: String = "Emma"
    )

    var state by mutableStateOf(State())
        private set

    val active: Long? get() = state.revision.takeIf { state.enabled }

    private val streams = mutableMapOf<String, Stream>()

    fun reset() {
        state = State()
        closeAll()
    }

    fun receive(event: RuntimeEvent) {
        when (event.type) {
            "speech.state" -> {
                val next = State(
                    event.payload.number("revision") ?: return,
                    event.bool("enabled") == true,
                    event.bool("configured") == true,
                    event.string("region") ?: return,
                    event.string("voice").orEmpty().ifEmpty { "Emma" }
                )
                if (state != next) {
                    state = next
                    closeAll()
                }
            }

            "speech.frame" -> {
                val stream = streams[event.string("stream")] ?: return
                val frame = event["frame"] as? JsonObject ?: return
                if (frame.string("kind") == "closed") {
                    stream.close(frame.string("problem"))
                } else {
                    stream.frame(frame)
                }
            }
        }
    }

    fun interruptStreams() {
        streams.values.toList().forEach { it.send(fields("kind" to "cancel")) }
        closeAll()
    }

    private fun closeAll() {
        streams.values.toList().forEach { it.close(null) }
        MessageReader.stopCloud()
    }

    suspend fun save(enabled: Boolean, key: String, region: String, voice: String, remove: Boolean = false) {
        commands.request(
            "speech.save",
            fields(
                "revision" to state.revision,
                "enabled" to enabled,
                "region" to region,
                "voice" to voice.trim().ifBlank { "Emma" },
                "key" to key.trim().takeIf { it.isNotEmpty() && enabled && !remove },
                "remove" to remove
            ).filterValues { it != JsonNull }
        )
    }

    inner class Stream(
        private val revision: Long,
        val frame: (JsonObject) -> Unit,
        private val ended: (String?) -> Unit
    ) {
        private val id = UuidV7.generate()
        private val epoch = commands.accountEpoch
        private val user = commands.accountUserId

        @Volatile
        private var feeding = false

        fun open(source: JsonObject, ready: () -> Unit = {}) {
            streams[id] = this
            scope.launch {
                if (streams[id] !== this@Stream) return@launch
                if (revision != active || !current()) return@launch close(null)
                try {
                    feeding = true
                    commands.request("speech.open", fields("revision" to revision, "stream" to id, "source" to source))
                    if (streams[id] === this@Stream) {
                        if (current() && revision == active) ready() else close(null)
                    }
                } catch (cancelled: CancellationException) {
                    cancel()
                    throw cancelled
                } catch (error: Exception) {
                    if (streams[id] === this@Stream) {
                        cancel()
                        ended(error.localizedMessage)
                    }
                }
            }
        }

        private fun current() = user != null && commands.accountUserId == user && commands.accountEpoch == epoch

        fun send(feed: JsonObject) =
            feeding && current() && commands.send("speech.feed", fields("stream" to id, "feed" to feed)) == Ffi.OK

        fun cancel() {
            if (streams.remove(id) != null) send(fields("kind" to "cancel"))
            feeding = false
        }

        fun close(problem: String?) {
            feeding = false
            if (streams.remove(id) != null) ended(problem)
        }
    }

    companion object {
        fun languages(): List<String> {
            val locales = LocaleList.getDefault()
            return (0 until minOf(10, locales.size())).map { locales[it].toLanguageTag() }.distinct()
        }
    }
}
