package com.kodosi.mobile.canvas

import com.kodosi.mobile.runtime.CommandSink
import com.kodosi.mobile.runtime.Ffi
import com.kodosi.mobile.runtime.LostAnswer
import com.kodosi.mobile.runtime.RuntimeEvent
import com.kodosi.mobile.runtime.UuidV7
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.runtime.number
import java.io.ByteArrayOutputStream
import java.util.Base64
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch

class DocumentLink(
    private val commands: CommandSink,
    private val scope: CoroutineScope,
    val session: String,
    private val key: String,
    private val video: Watch? = null,
    private val onClose: (DocumentLink) -> Unit
) {
    sealed interface News {
        data object Open : News

        data class Lost(val reason: String?) : News

        data object Closed : News
    }

    interface Watch {
        fun watch(pipe: String)

        fun unwatch(pipe: String)
    }

    var pipe: String? = null
        private set

    private var recovering: Job? = null
    private var next: Long? = null
    private var filling = ByteArrayOutputStream()
    var onFrame: (ByteArray) -> Unit = {}
    var onNews: (News) -> Unit = {}

    suspend fun open() {
        detach()
        register()
    }

    private suspend fun register() {
        val opening = UuidV7.generate()
        pipe = opening
        try {
            commands.request("document.open", fields("sessionId" to session, "pipe" to opening, "key" to key))
            if (pipe == opening) video?.watch(opening)
        } catch (_: LostAnswer) {
            // App catch-up renews every link on its owner dispatcher, including
            // this one. Retrying here too can race a second registration.
        } catch (failure: Exception) {
            if (pipe == opening) {
                shut(opening)
                throw failure
            }
            if (failure is CancellationException) throw failure
        }
    }

    fun renewAfterLoss() {
        if (pipe == null) return
        detach()
        onNews(News.Lost(null))
        recovering = scope.launch(start = CoroutineStart.UNDISPATCHED) {
            try {
                register()
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (failure: Exception) {
                onNews(News.Lost(failure.message))
                onNews(News.Closed)
            }
        }
    }

    /** True only when the runtime accepted every part on this pipe. */
    fun send(bytes: ByteArray, motion: Boolean = false): Boolean {
        val pipe = pipe ?: return false
        if (next == null || bytes.isEmpty()) return false
        var offset = 0
        while (offset < bytes.size) {
            val end = minOf(offset + PART_BYTES, bytes.size)
            val result = commands.send(
                "document.send",
                fields(
                    "pipe" to pipe,
                    "more" to (end < bytes.size),
                    "data" to Base64.getEncoder().encodeToString(bytes.copyOfRange(offset, end))
                )
            )
            if (result != Ffi.OK) {
                if (result == Ffi.BUSY && motion && offset == 0 && end == bytes.size) return false
                renewAfterLoss()
                return false
            }
            offset = end
        }
        return true
    }

    fun receive(event: RuntimeEvent) {
        val pipe = pipe ?: return
        if (event.string("pipe") != pipe) return
        when (event.type) {
            "document.opened" -> {
                filling.reset()
                next = 0
                onNews(News.Open)
            }

            "document.lost" -> {
                next = null
                filling.reset()
                onNews(News.Lost(event.string("message")))
            }

            "document.closed" -> {
                this.pipe = null
                next = null
                filling.reset()
                video?.unwatch(pipe)
                onNews(News.Closed)
            }

            "document.frame" -> frame(event)
        }
    }

    private fun frame(event: RuntimeEvent) {
        val expected = next ?: return
        val data = event.string("data")?.let { runCatching { Base64.getDecoder().decode(it) }.getOrNull() }
        val more = event.bool("more")
        if (event.payload.number("sequence") != expected || more == null || data == null ||
            filling.size().toLong() + data.size > MAX_FRAME_BYTES
        ) {
            renewAfterLoss()
            return
        }
        next = expected + 1
        filling.write(data)
        if (!more) {
            val frame = filling.toByteArray()
            filling = ByteArrayOutputStream()
            onFrame(frame)
        }
    }

    private fun shut(current: String) {
        pipe = null
        next = null
        filling.reset()
        video?.unwatch(current)
        commands.send("document.close", fields("pipe" to current))
    }

    fun detach() {
        pipe?.let(::shut)
        recovering?.cancel()
        recovering = null
    }

    fun close() {
        detach()
        onFrame = {}
        onNews = {}
        onClose(this)
    }

    private companion object {
        const val MAX_FRAME_BYTES = 64 * 1024 * 1024
        const val PART_BYTES = 256 * 1024
    }
}
