package com.kodosi.mobile.canvas

import com.kodosi.mobile.chat.ChatPictureCache
import com.kodosi.mobile.chat.SessionChat
import com.kodosi.mobile.runtime.CommandSink
import com.kodosi.mobile.runtime.RuntimeEvent
import com.kodosi.mobile.runtime.RuntimeFailure
import com.kodosi.mobile.runtime.UuidV7
import com.kodosi.mobile.runtime.Words
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.runtime.number
import com.kodosi.mobile.runtime.string
import com.kodosi.mobile.runtime.value
import com.kodosi.mobile.sessions.RuntimeSession
import java.io.ByteArrayOutputStream
import java.io.File
import java.util.Base64
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.sync.Semaphore
import kotlinx.coroutines.sync.withPermit
import kotlinx.serialization.json.JsonObject

class CanvasStore(private val commands: CommandSink, private val words: Words) {
    private data class Cached(val session: String, val key: String, val revision: Long)

    private val cache = LinkedHashMap<Cached, ByteArray>(16, 0.75f, true)
    private val links = mutableSetOf<DocumentLink>()
    private val chats = mutableMapOf<String, SessionChat>()
    private val opened = mutableMapOf<String, Long>()
    internal val pictures = ChatPictureCache()
    private val pictureRequests = Semaphore(PICTURE_REQUESTS)

    // The terminals whose browser this device woke since it fell asleep.
    private val woken = mutableSetOf<String>()
    private val started = System.currentTimeMillis()
    private var observed: List<RuntimeSession>? = null
    val news: StateFlow<Map<String, String>>
        field = MutableStateFlow<Map<String, String>>(emptyMap())
    private var generation = 0

    var unreadableChatFrame: (String) -> Unit = {}

    fun reset() {
        generation++
        chats.values.forEach(SessionChat::close)
        chats.clear()
        links.toList().forEach(DocumentLink::close)
        cache.clear()
        pictures.clear()
        opened.clear()
        woken.clear()
        observed = null
        news.value = emptyMap()
    }

    fun observe(sessions: List<RuntimeSession>) {
        if (sessions == observed) return
        observed = sessions
        val present = sessions.map { it.id }.toSet()
        cache.keys.removeAll { it.session !in present }
        opened.keys.retainAll(present)
        woken.retainAll(sessions.filter { it.canvas?.browser?.state == "asleep" }.map { it.id }.toSet())
        chats.entries.removeAll { (session, chat) -> (session !in present).also { gone -> if (gone) chat.close() } }
        news.value = sessions.mapNotNull { session ->
            val show = session.canvas?.latestNotice ?: return@mapNotNull null
            if (show.at > (opened[session.id] ?: started)) session.id to show.key else null
        }.toMap()
    }

    fun saw(session: RuntimeSession) {
        session.canvas?.latestNotice?.let { opened[session.id] = it.at }
        news.value = news.value - session.id
    }

    fun newShow(session: RuntimeSession): CanvasOpen? =
        session.canvas?.open?.takeIf { it.at > (opened[session.id] ?: started) }

    fun receive(event: RuntimeEvent) {
        links.toList().forEach { it.receive(event) }
    }

    fun renewPipes() {
        links.toList().forEach(DocumentLink::renewAfterLoss)
    }

    fun link(session: String, key: String): DocumentLink = DocumentLink(commands, session, key) {
        links.remove(it)
    }
        .also { links.add(it) }

    // Keep each session's chat (and draft input) alive in the store for the life of the session.
    fun chat(session: String): SessionChat =
        chats.getOrPut(session) { SessionChat(this, session) { unreadableChatFrame(it) } }

    suspend fun ask(session: String, request: JsonObject): JsonObject =
        commands.request("canvas.request", fields("sessionId" to session, "request" to request)).value("answer")

    /**
     * Sends a message on the chat [pipe], and returns once the runtime has it on its way. The runtime reads the
     * [pictures] from their files off the main thread.
     */
    suspend fun sendMessage(pipe: String, id: String, text: String, pictures: List<File>) {
        commands.request(
            "chat.send",
            fields(
                "pipe" to pipe,
                "messageId" to id,
                "text" to text,
                "pictures" to pictures.map(File::getAbsolutePath)
            )
        )
    }

    /**
     * The file on this device of the picture [name] of the chat on [pipe], or of its small copy, which the runtime
     * fetches from the session's computer once and keeps for a while. A few go at a time, which leaves room for the
     * app's other requests.
     */
    suspend fun picture(pipe: String, name: String, small: Boolean): File = pictureRequests.withPermit {
        val answer = commands.request("chat.picture", fields("pipe" to pipe, "name" to name, "small" to small))
        File(answer.string("file") ?: throw RuntimeFailure(words.didNotWork))
    }

    fun stored(session: String, item: CanvasItem): ByteArray? = cache[Cached(session, item.key, item.revision)]

    suspend fun content(session: String, item: CanvasItem): ByteArray {
        val cached = Cached(session, item.key, item.revision)
        cache[cached]?.let { return it }
        val epoch = generation
        var revision = item.revision
        repeat(4) {
            val result = ByteArrayOutputStream()
            var total: Long? = null
            while (total == null || result.size().toLong() < total) {
                val answer = ask(
                    session,
                    fields(
                        "type" to "read",
                        "key" to item.key,
                        "revision" to revision,
                        "offset" to result.size()
                    )
                )
                if (epoch != generation) throw RuntimeFailure(words.accountChanged)
                if (answer.string("answer") == "stale") {
                    revision = answer.number("revision") ?: throw RuntimeFailure(words.didNotWork)
                    break
                }
                val size = answer.number("total") ?: throw RuntimeFailure(words.didNotWork)
                val part = answer.string("data")?.let { runCatching { Base64.getDecoder().decode(it) }.getOrNull() }
                    ?: throw RuntimeFailure(words.didNotWork)
                if (answer.string("answer") != "part" || answer.string("key") != item.key ||
                    answer.number("revision") != revision || answer.number("offset") != result.size().toLong() ||
                    size !in 0..MAX_FILE_BYTES.toLong() || result.size() + part.size > size ||
                    (part.isEmpty() && result.size().toLong() != size) || (total != null && total != size)
                ) {
                    throw RuntimeFailure(words.didNotWork)
                }
                total = size
                result.write(part)
                if (result.size().toLong() == total) {
                    val bytes = result.toByteArray()
                    if (epoch != generation) throw RuntimeFailure(words.accountChanged)
                    cache[Cached(session, item.key, revision)] = bytes
                    while (cache.values.sumOf { it.size.toLong() } > MAX_CACHE_BYTES && cache.size > 1) {
                        cache.remove(cache.keys.first())
                    }
                    return bytes
                }
            }
        }
        throw RuntimeFailure(words.didNotWork)
    }

    suspend fun attach(session: String, name: String, bytes: ByteArray, page: Boolean = false): String? {
        require(bytes.size <= MAX_FILE_BYTES)
        val epoch = generation
        val upload = UuidV7.generate()
        var offset = 0
        var key: String?
        do {
            if (epoch != generation) throw RuntimeFailure(words.accountChanged)
            val end = minOf(offset + PART_BYTES, bytes.size)
            key = ask(
                session,
                fields(
                    "type" to "attach",
                    "upload" to upload,
                    "name" to name,
                    "offset" to offset,
                    "data" to Base64.getEncoder().encodeToString(bytes.copyOfRange(offset, end)),
                    "last" to (end == bytes.size),
                    "page" to page
                )
            ).string("key")
            if (epoch != generation) throw RuntimeFailure(words.accountChanged)
            offset = end
        } while (offset < bytes.size)
        return key
    }

    suspend fun remove(session: String, key: String) {
        ask(session, fields("type" to "remove", "keys" to listOf(key)))
        cache.keys.removeAll { it.session == session && it.key == key }
    }

    // An empty keys list tells the canvas protocol to remove all files.
    suspend fun removeAll(session: String) {
        ask(session, fields("type" to "remove", "keys" to emptyList<String>()))
        cache.keys.removeAll { it.session == session }
    }

    suspend fun trash(session: String, key: String) {
        ask(session, fields("type" to "trash", "key" to key))
        cache.keys.removeAll { it.session == session && it.key == key }
    }

    suspend fun wake(session: String) {
        ask(session, fields("type" to "act", "action" to fields("do" to "wake")))
    }

    // Wakes a terminal's asleep browser when someone opens it here, once while it sleeps.
    suspend fun wakeOnce(session: String) {
        if (!woken.add(session)) return
        try {
            wake(session)
        } catch (failure: Exception) {
            woken -= session
            throw failure
        }
    }

    // Puts the computer's screen on the canvas, which only its owner's devices do.
    suspend fun showScreen(session: String) {
        ask(session, fields("type" to "showScreen"))
    }

    companion object {
        const val MAX_FILE_BYTES = 32 * 1024 * 1024
        const val PART_BYTES = 256 * 1024
        private const val MAX_CACHE_BYTES = 64 * 1024 * 1024
        private const val PICTURE_REQUESTS = 4
    }
}
