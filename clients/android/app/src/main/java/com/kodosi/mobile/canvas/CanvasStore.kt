package com.kodosi.mobile.canvas

import com.kodosi.mobile.chat.ChatPictureCache
import com.kodosi.mobile.chat.SessionChat
import com.kodosi.mobile.runtime.CommandSink
import com.kodosi.mobile.runtime.RuntimeEvent
import com.kodosi.mobile.runtime.RuntimeFailure
import com.kodosi.mobile.runtime.Words
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.runtime.number
import com.kodosi.mobile.runtime.string
import com.kodosi.mobile.runtime.value
import com.kodosi.mobile.sessions.RuntimeSession
import java.io.ByteArrayOutputStream
import java.io.File
import java.util.Base64
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.sync.Semaphore
import kotlinx.coroutines.sync.withPermit
import kotlinx.serialization.json.JsonObject

class CanvasStore(private val commands: CommandSink, private val words: Words, private val scope: CoroutineScope) {
    private data class Cached(val session: String, val key: String, val revision: Long)

    private val cache = LinkedHashMap<Cached, ByteArray>(16, 0.75f, true)
    private val links = mutableSetOf<DocumentLink>()
    private val chats = mutableMapOf<String, SessionChat>()
    private val desktops = mutableMapOf<String, DesktopControl>()
    private val seenNotices = mutableMapOf<String, Long>()
    internal val pictures = ChatPictureCache()
    private val pictureRequests = Semaphore(PICTURE_REQUESTS)

    private val woken = mutableSetOf<String>()
    private var observed: List<RuntimeSession>? = null
    val news: StateFlow<Map<String, String>>
        field = MutableStateFlow<Map<String, String>>(emptyMap())
    private var generation = 0

    var unreadableChatFrame: (String) -> Unit = {}

    fun reset() {
        generation++
        chats.values.forEach(SessionChat::close)
        chats.clear()
        desktops.values.forEach(DesktopControl::close)
        desktops.clear()
        links.toList().forEach(DocumentLink::close)
        cache.clear()
        pictures.clear()
        seenNotices.clear()
        woken.clear()
        observed = null
        news.value = emptyMap()
    }

    fun observe(sessions: List<RuntimeSession>) {
        if (sessions == observed) return
        observed = sessions
        val byId = sessions.associateBy { it.id }
        val present = byId.keys
        cache.keys.removeAll { it.session !in present }
        seenNotices.keys.retainAll(present)
        woken.retainAll(sessions.filter { it.canvas?.browser?.state == "asleep" }.map { it.id }.toSet())
        chats.entries.removeAll { (session, chat) -> (session !in present).also { gone -> if (gone) chat.close() } }
        desktops.entries.removeAll { (id, control) ->
            val session = byId[id]
            val gone = session == null || !session.hasDesktopRun || session.incarnationId != control.incarnation
            if (gone) {
                control.close(
                    ended =
                        session != null && session.hasPrivateDesktop && session.incarnationId == control.incarnation
                )
            } else {
                control.observe(session)
            }
            gone
        }
        news.value = sessions.mapNotNull { session ->
            if (!session.isConnected && session.canvas == null) return@mapNotNull null
            val show = session.canvas?.latestNotice
            val seen = seenNotices.getOrPut(session.id) { show?.at ?: Long.MIN_VALUE }
            if (show != null && show.at > seen) session.id to show.key else null
        }.toMap()
    }

    fun saw(session: RuntimeSession) {
        session.canvas?.latestNotice?.let { seenNotices[session.id] = it.at }
        news.value = news.value - session.id
    }

    fun newShow(session: RuntimeSession): CanvasOpen? = seenNotices[session.id]?.let { seen ->
        session.canvas?.open?.takeIf { it.at > seen }
    }

    fun receive(event: RuntimeEvent) {
        links.toList().forEach { it.receive(event) }
    }

    fun renewPipes() {
        desktops.values.forEach(DesktopControl::endTakeover)
        links.toList().forEach(DocumentLink::renewAfterLoss)
    }

    fun link(session: String, key: String): DocumentLink = DocumentLink(commands, scope, session, key) {
        links.remove(it)
    }
        .also { links.add(it) }

    internal val unavailable get() = words.unavailable
    internal val takeoverFailed get() = words.takeoverFailed
    internal fun reportTakeoverFailure() = commands.onFailure(takeoverFailed)

    internal val account get() = commands.accountUserId to commands.accountEpoch

    fun chat(session: String): SessionChat =
        chats.getOrPut(session) { SessionChat(this, session, scope) { unreadableChatFrame(it) } }

    internal fun releaseIdleHistory() {
        chats.values.forEach(SessionChat::releaseIdleHistory)
    }

    internal fun desktop(session: RuntimeSession): DesktopControl {
        val current = desktops[session.id]
        if (current?.incarnation == session.incarnationId) return current
        current?.close()
        return DesktopControl(this, session, scope).also {
            desktops[session.id] = it
            it.observe(session)
        }
    }

    suspend fun ask(session: String, request: JsonObject): JsonObject =
        commands.request("canvas.request", fields("sessionId" to session, "request" to request)).value("answer")

    suspend fun sendMessage(
        pipe: String,
        destination: String,
        id: String,
        text: String,
        pictures: List<File>,
        files: List<File>,
        promptFor: Pair<String, String>? = null,
        literal: Boolean = false
    ) {
        val payload = buildList<Pair<String, Any?>> {
            add("pipe" to pipe)
            add("destination" to destination)
            add("messageId" to id)
            add("text" to text)
            add("pictures" to pictures.map(File::getAbsolutePath))
            add("files" to files.map(File::getAbsolutePath))
            if (literal) add("literal" to true)
            if (promptFor != null) {
                add("promptFor" to fields("agent" to promptFor.first, "incarnationId" to promptFor.second))
            }
        }
        commands.request("chat.send", fields(*payload.toTypedArray()))
    }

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

    suspend fun attach(session: String, path: String, page: Boolean = false): String? = commands.request(
        "canvas.attach",
        fields("sessionId" to session, "path" to path, "page" to page)
    ).value<JsonObject>("answer").string("key")

    suspend fun remove(session: String, key: String) {
        ask(session, fields("type" to "remove", "keys" to listOf(key)))
        cache.keys.removeAll { it.session == session && it.key == key }
    }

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

    suspend fun wakeOnce(session: String) {
        if (!woken.add(session)) return
        try {
            wake(session)
        } catch (failure: Exception) {
            woken -= session
            throw failure
        }
    }

    suspend fun showScreen(session: String) {
        ask(session, fields("type" to "showScreen"))
    }

    private companion object {
        const val MAX_FILE_BYTES = 32 * 1024 * 1024
        const val MAX_CACHE_BYTES = 64 * 1024 * 1024
        const val PICTURE_REQUESTS = 4
    }
}
