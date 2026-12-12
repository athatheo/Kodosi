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

class DocumentLink(
    private val commands: CommandSink,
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

    private var registering: String? = null
    private var next: Long? = null
    private var filling = ByteArrayOutputStream()
    var onFrame: (ByteArray) -> Unit = {}
    var onNews: (News) -> Unit = {}

    suspend fun open() {
        detach()
        val opening = UuidV7.generate()
        pipe = opening
        next = null
        filling.reset()
        try {
            register(opening)
        } catch (failure: Exception) {
            if (pipe == opening) {
                shut(opening)
                pipe = null
            }
            throw failure
        }
    }

    fun renewAfterLoss() {
        val pipe = pipe ?: return
        if (pipe != registering) renew(pipe)
    }

    /** True only when the runtime accepted every part on this pipe. */
    fun send(bytes: ByteArray): Boolean {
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
                renew(pipe)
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
                filling.reset()
                video?.unwatch(pipe)
                onNews(News.Closed)
            }

            "document.frame" -> frame(pipe, event)
        }
    }

    private fun frame(pipe: String, event: RuntimeEvent) {
        val expected = next ?: return
        val data = event.string("data")?.let { runCatching { Base64.getDecoder().decode(it) }.getOrNull() }
        val more = event.bool("more")
        if (event.payload.number("sequence") != expected || more == null || data == null ||
            filling.size().toLong() + data.size > MAX_FRAME_BYTES
        ) {
            renew(pipe)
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

    private suspend fun register(pipe: String) {
        registering = pipe
        try {
            while (true) {
                try {
                    commands.request("document.open", fields("sessionId" to session, "pipe" to pipe, "key" to key))
                    if (this.pipe == pipe) video?.watch(pipe)
                    return
                } catch (lost: LostAnswer) {
                    if (this.pipe != pipe) throw lost
                    shut(pipe)
                }
            }
        } finally {
            if (registering == pipe) registering = null
        }
    }

    private fun renew(pipe: String) {
        shut(pipe)
        if (commands.send("document.open", fields("sessionId" to session, "pipe" to pipe, "key" to key)) != Ffi.OK) {
            this.pipe = null
            onNews(News.Closed)
            return
        }
        video?.watch(pipe)
    }

    private fun shut(pipe: String) {
        filling.reset()
        next = null
        video?.unwatch(pipe)
        commands.send("document.close", fields("pipe" to pipe))
    }

    fun detach() {
        val current = pipe ?: return
        pipe = null
        filling.reset()
        video?.unwatch(current)
        commands.send("document.close", fields("pipe" to current))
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
