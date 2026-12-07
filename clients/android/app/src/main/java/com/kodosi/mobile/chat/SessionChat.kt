package com.kodosi.mobile.chat

import androidx.compose.ui.graphics.ImageBitmap
import com.kodosi.mobile.canvas.CanvasStore
import com.kodosi.mobile.canvas.DocumentLink
import com.kodosi.mobile.runtime.RuntimeFailure
import com.kodosi.mobile.runtime.RuntimeJson
import com.kodosi.mobile.runtime.UuidV7
import com.kodosi.mobile.runtime.fields
import java.io.File
import java.io.IOException
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.getAndUpdate
import kotlinx.coroutines.flow.mapNotNull
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.serialization.json.JsonObject

data class ChatView(
    val chat: ChatSnapshot? = null,
    val linked: Boolean = false,
    val failure: String? = null,
    val answers: Map<String, ChatAnswer> = emptyMap()
) {
    val state: ChatState get() = chat?.state ?: ChatState.AWAY
    val items: List<ChatItem> get() = chat?.items.orEmpty()
    val asks: List<ChatAsk> get() = chat?.asks.orEmpty()
    val queued: List<ChatQueued> get() = chat?.queued.orEmpty()
    val tasks: List<ChatTask> get() = chat?.tasks.orEmpty()
    val commands: List<ChatCommand> get() = chat?.commands.orEmpty()
    val settings: List<ChatSetting> get() = chat?.settings.orEmpty()
    val peers: List<ChatPeer> get() = chat?.peers.orEmpty()
    val facts: ChatFacts get() = chat?.facts ?: ChatFacts()
    val now: ChatNow? get() = chat?.now

    val question: ChatAsk? get() = asks.firstOrNull { it.id !in answers }
    val working: Boolean get() = state == ChatState.WORKING || state == ChatState.ASKING
    val canWrite: Boolean get() = linked && state != ChatState.AWAY

    fun item(id: String): ChatItem? = chat?.items?.lastOrNull { it.id == id }

    fun control(draft: String): ChatControl? {
        val text = draft.trim()
        if (!text.startsWith("/")) return null
        val name = text.drop(1)
        return commands.firstOrNull { it.name == name }?.opens
    }
}

class SessionChat internal constructor(
    private val store: CanvasStore,
    val session: String,
    private val unreadable: (String) -> Unit
) {
    val view: StateFlow<ChatView>
        field = MutableStateFlow(ChatView())

    var draft = ""
        set(value) {
            if (value != field) attempt.value = null
            field = value
        }

    val attempt: StateFlow<Attempt?>
        field = MutableStateFlow(null)

    data class Attempt(val id: String, val words: String, val files: List<String>) {
        fun saved(): List<String> = listOf(id, words) + files

        companion object {
            fun of(saved: List<String>): Attempt? =
                if (saved.size < 2) null else Attempt(saved[0], saved[1], saved.drop(2))
        }
    }

    fun resume(draft: String, attempt: Attempt?) {
        if (this.draft.isNotEmpty() || this.attempt.value != null) return
        this.draft = draft
        this.attempt.value = attempt
    }

    /**
     * Words for the end of the draft that come from outside the composer. Its field keeps its own text
     * while another screen shows, so it takes these words when it shows again.
     */
    val written: StateFlow<String>
        field = MutableStateFlow("")

    val attached: StateFlow<List<DraftAttachment>>
        field = MutableStateFlow(emptyList())

    val preparing: StateFlow<Int>
        field = MutableStateFlow(0)

    private val readying = Mutex()

    val sending: StateFlow<Boolean>
        field = MutableStateFlow(false)

    val unsent: StateFlow<String?>
        field = MutableStateFlow(null)

    private var link: DocumentLink? = null
    private var watchers = 0

    private var awaitsSnapshot = true

    private val openings = MutableStateFlow(0)

    suspend fun watch() {
        watchers++
        try {
            if (link == null) connect()
            awaitCancellation()
        } finally {
            watchers--
            if (watchers == 0) close()
        }
    }

    fun write(words: String) {
        written.update { joinedWords(it, words) }
    }

    fun take(): String = written.getAndUpdate { "" }

    internal fun close() {
        link?.close()
        link = null
        view.update { it.copy(linked = false) }
    }

    private suspend fun connect() {
        val next = store.link(session, KEY)
        link = next
        next.onFrame = ::receive
        next.onNews = news@{ news ->
            if (link !== next) return@news
            when (news) {
                DocumentLink.News.Open -> awaitsSnapshot = true

                is DocumentLink.News.Lost -> view.update { it.copy(linked = false, failure = news.reason) }

                DocumentLink.News.Closed -> {
                    link = null
                    next.close()
                    view.update { it.copy(linked = false) }
                }
            }
        }
        try {
            next.open()
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (failure: Exception) {
            if (link === next) {
                link = null
                next.close()
            }
            view.update { it.copy(failure = failure.message) }
        }
    }

    /** Sends a standalone prompt without touching composer drafts, attachments, or pending questions. */
    suspend fun sendStandalone(text: String, promptFor: Pair<String, String>): Boolean {
        val words = text.trim()
        if (words.isEmpty()) return false
        watchers += 1
        return try {
            if (link == null) {
                connect()
            }
            withTimeoutOrNull(5_000L) {
                view.first { (it.linked && it.facts.agent != null) || it.failure != null || link == null }
            }
            val current = view.value
            val pipe = link?.pipe
            if (!current.canWrite || current.question != null || pipe == null ||
                current.facts.agent != promptFor.first
            ) {
                false
            } else {
                store.sendMessage(pipe, UuidV7.generate(), words, emptyList(), emptyList(), promptFor)
                true
            }
        } catch (_: RuntimeFailure) {
            false
        } finally {
            watchers = (watchers - 1).coerceAtLeast(0)
            if (watchers == 0) {
                link?.close()
                link = null
                view.update { it.copy(linked = false) }
            }
        }
    }

    fun submit(text: String, scope: CoroutineScope, done: (Boolean) -> Unit): Boolean {
        val words = text.trim()
        val current = view.value
        if (!current.canWrite) return false
        val question = current.question
        if (question != null) {
            if (words.isEmpty()) return false
            answer(question, ChatAnswer.Deny(words))
            done(true)
            return true
        }
        val sent = attached.value
        val pipe = link?.pipe
        if ((words.isEmpty() && sent.isEmpty()) || preparing.value > 0 || sending.value || pipe == null) return false
        val files = sent.map { it.file.absolutePath }
        val message = attempt.value?.takeIf { it.words == words && it.files == files }
            ?: Attempt(UuidV7.generate(), words, files)
        attempt.value = message
        sending.value = true
        unsent.value = null
        scope.launch {
            val taken = try {
                store.sendMessage(
                    pipe,
                    message.id,
                    words,
                    sent.filterIsInstance<DraftPicture>().map { it.file },
                    sent.filterIsInstance<DraftFile>().map { it.file }
                )
                attached.update { held -> held - sent.toSet() }
                attempt.value = null
                true
            } catch (failure: RuntimeFailure) {
                unsent.value = failure.message
                false
            } finally {
                sending.value = false
            }
            done(taken)
            if (taken) sent.forEach { it.discard() }
        }
        return true
    }

    suspend fun attach(
        prepare: suspend (attached: List<DraftAttachment>) -> DraftAttachment,
        fits: (attached: List<DraftAttachment>, added: DraftAttachment) -> Boolean
    ): Boolean {
        preparing.update { it + 1 }
        try {
            return readying.withLock {
                val added = prepare(attached.value)
                if (!fits(attached.value, added)) {
                    added.discard()
                    return@withLock false
                }
                attached.update { it + added }
                attempt.value = null
                unsent.value = null
                true
            }
        } finally {
            preparing.update { it - 1 }
        }
    }

    suspend fun detach(attachment: DraftAttachment) {
        attached.update { held -> held.filterNot { it === attachment } }
        attempt.value = null
        attachment.discard()
    }

    internal suspend fun pictureFile(name: String, small: Boolean): File {
        val pipe = view.mapNotNull { if (it.linked) link?.pipe else null }.first()
        return store.picture(pipe, name, small)
    }

    internal fun picture(key: PictureKey): Flow<ImageBitmap?> = flow {
        while (true) {
            view.first { it.linked }
            val opened = openings.value
            val image = try {
                store.pictures.image(key) { pictureFile(key.name, key.small) }
            } catch (_: RuntimeFailure) {
                null
            } catch (_: IOException) {
                null
            }
            emit(image)
            if (image != null) return@flow
            openings.first { it > opened }
        }
    }

    internal fun keptPicture(key: PictureKey): ImageBitmap? = store.pictures.kept(key)

    fun answer(ask: ChatAsk, answer: ChatAnswer) {
        val current = view.value
        if (ask.id in current.answers || !current.linked) return
        view.update { it.copy(answers = it.answers + (ask.id to answer)) }
        request(ChatRequest.Answer(ask.id, answer))
    }

    fun handOff(peer: ChatPeer): Boolean {
        if (!view.value.canWrite) return false
        request(ChatRequest.HandOff(peer.terminal))
        return true
    }

    fun unqueue(queued: ChatQueued) = request(ChatRequest.Unqueue(queued.id))

    fun stop() = request(ChatRequest.Stop)

    fun askSettings() = request(ChatRequest.Settings)

    fun set(setting: ChatSetting, value: String) {
        view.update { current ->
            val chat = current.chat ?: return@update current
            current.copy(
                chat = chat.copy(
                    settings = chat.settings.map {
                        if (it.key == setting.key) it.copy(value = value, refusal = null) else it
                    }
                )
            )
        }
        request(ChatRequest.Set(setting.key, value))
    }

    private fun request(request: ChatRequest) {
        link?.send(request.json().toString().encodeToByteArray())
    }

    internal fun receive(bytes: ByteArray) {
        val frame = try {
            val read = RuntimeJson.decodeFromString(ChatFrame.serializer(), bytes.decodeToString())
            require((read.snapshot == null) != (read.update == null)) { "a chat frame without one snapshot or update" }
            read
        } catch (failure: IllegalArgumentException) {
            unreadable(failure.message.orEmpty())
            if (!awaitsSnapshot) renew()
            return
        }
        frame.snapshot?.let { snapshot ->
            awaitsSnapshot = false
            view.update { it.copy(chat = snapshot, answers = emptyMap(), linked = true, failure = null) }
            openings.update { it + 1 }
        }
        frame.update?.let { update ->
            val chat = view.value.chat
            if (awaitsSnapshot || chat == null || update.revision <= chat.revision) return
            if (update.revision != chat.revision + 1) {
                renew()
                return
            }
            val next = chat.applying(update)
            view.update { it.copy(chat = next, answers = it.answers.asked(next)) }
        }
    }

    private fun renew() {
        val current = link ?: return
        awaitsSnapshot = true
        view.update { it.copy(linked = false) }
        current.renewAfterLoss()
    }

    private fun Map<String, ChatAnswer>.asked(chat: ChatSnapshot): Map<String, ChatAnswer> =
        if (isEmpty()) this else filterKeys { id -> chat.asks.any { it.id == id } }

    private companion object {
        const val KEY = "chat"
    }
}

internal fun ChatSnapshot.applying(update: ChatUpdate): ChatSnapshot {
    val items = items.toMutableList()
    var asks = asks
    var queued = queued
    var tasks = tasks
    var commands = commands
    var settings = settings
    var peers = peers
    var facts = facts
    var state = state
    var now = now
    for (change in update.changes) {
        when (change) {
            is ChatChange.Item -> {
                val index = items.indexOfLast { it.id == change.item.id }
                if (index >= 0) items[index] = change.item else items += change.item
            }

            is ChatChange.Text -> {
                val index = items.indexOfLast { it.id == change.id }
                val item = items.getOrNull(index) ?: continue
                val appended = when (val body = item.body) {
                    is ChatBody.Text -> body.copy(text = body.text + change.text)
                    is ChatBody.Reasoning -> body.copy(text = body.text + change.text)
                    else -> continue
                }
                items[index] = item.copy(body = appended)
            }

            is ChatChange.Remove -> items.removeAll { it.id == change.id }

            is ChatChange.Asks -> asks = change.asks

            is ChatChange.Queued -> queued = change.queued

            is ChatChange.Tasks -> tasks = change.tasks

            is ChatChange.Commands -> commands = change.commands

            is ChatChange.Settings -> settings = change.settings

            is ChatChange.Peers -> peers = change.peers

            is ChatChange.Facts -> facts = change.facts

            is ChatChange.State -> {
                state = change.state
                now = change.now
            }

            ChatChange.Reset -> {
                items.clear()
                asks = emptyList()
                tasks = emptyList()
            }
        }
    }
    return copy(
        revision = update.revision,
        state = state,
        now = now,
        facts = facts,
        items = items,
        asks = asks,
        queued = queued,
        tasks = tasks,
        commands = commands,
        settings = settings,
        peers = peers
    )
}

internal sealed interface ChatRequest {
    data class HandOff(val terminal: String) : ChatRequest

    data class Unqueue(val id: String) : ChatRequest

    data class Answer(val ask: String, val answer: ChatAnswer) : ChatRequest

    data object Stop : ChatRequest

    data object Settings : ChatRequest

    data class Set(val key: String, val value: String) : ChatRequest

    fun json(): JsonObject = when (this) {
        is HandOff -> fields("do" to "handOff", "terminal" to terminal)
        is Unqueue -> fields("do" to "unqueue", "id" to id)
        is Answer -> fields("do" to "answer", "ask" to ask, "answer" to answer.json())
        Stop -> fields("do" to "stop")
        Settings -> fields("do" to "settings")
        is Set -> fields("do" to "set", "key" to key, "value" to value)
    }
}

sealed interface ChatAnswer {
    data object Allow : ChatAnswer

    data object Always : ChatAnswer

    data class Deny(val text: String?) : ChatAnswer

    data class Answers(val answers: List<List<String>>) : ChatAnswer

    data class Plan(val choice: PlanChoice) : ChatAnswer

    fun json(): JsonObject = when (this) {
        Allow -> fields("kind" to "allow")

        Always -> fields("kind" to "always")

        is Deny -> if (text == null) fields("kind" to "deny") else fields("kind" to "deny", "text" to text)

        is Answers -> fields("kind" to "answers", "answers" to answers)

        is Plan -> fields(
            "kind" to "plan",
            "choice" to RuntimeJson.encodeToJsonElement(PlanChoice.serializer(), choice)
        )
    }
}
