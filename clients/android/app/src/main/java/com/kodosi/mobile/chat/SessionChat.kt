package com.kodosi.mobile.chat

import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.clearText
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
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
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.mapNotNull
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.serialization.json.JsonObject

internal data class ChatTarget(val destination: String, val question: ChatAsk? = null)

data class ChatView(
    val chat: ChatSnapshot? = null,
    val linked: Boolean = false,
    val failure: String? = null,
    val canReopen: Boolean = false,
    val answers: Map<String, ChatAnswer> = emptyMap(),
    val unconfirmed: Map<String, ChatAnswer> = emptyMap()
) {
    val state: ChatState get() = chat?.state ?: ChatState.AWAY
    val items: List<ChatItem> get() = chat?.items.orEmpty()
    val asks: List<ChatAsk> get() = chat?.asks.orEmpty()
    val queued: List<ChatQueued> get() = chat?.queued.orEmpty()
    val tasks: List<ChatTask> get() = chat?.tasks.orEmpty()
    val helpers: List<ChatHelper> get() = chat?.helpers.orEmpty()
    val commands: List<ChatCommand> get() = chat?.commands.orEmpty()
    val settings: List<ChatSetting> get() = chat?.settings.orEmpty()
    val peers: List<ChatPeer> get() = chat?.peers.orEmpty()
    val facts: ChatFacts get() = chat?.facts ?: ChatFacts()
    val now: ChatNow? get() = chat?.now

    val question: ChatAsk? get() = asks.firstOrNull { it.id !in answers }
    internal val target: ChatTarget? get() = chat?.let { ChatTarget(it.destination, question) }
    val displayedQuestion: ChatAsk? get() = question ?: asks.lastOrNull()
    val working: Boolean get() = state == ChatState.WORKING || state == ChatState.ASKING
    val canWrite: Boolean get() = linked && state != ChatState.AWAY
    val canCompose: Boolean get() = canWrite && question?.body != AskBody.Terminal

    fun item(id: String): ChatItem? = chat?.items?.lastOrNull { it.id == id }

    fun control(draft: String): ChatControl? {
        if (question != null) return null
        val text = draft.trim()
        if (!text.startsWith("/")) return null
        val name = text.drop(1)
        return commands.firstOrNull { it.name == name }?.opens
    }
}

@Stable
class ChatWriting internal constructor(text: String) {
    internal data class Version(val text: String, val rewritten: Int)

    internal var version by mutableStateOf(Version(text, 0))
        private set

    val text: String get() = version.text

    internal fun append(words: String) {
        version = version.copy(text = text + words)
    }

    internal fun set(words: String) {
        if (words == text) return
        version = Version(words, if (words.startsWith(text)) version.rewritten else version.rewritten + 1)
    }
}

@Stable
internal class QuestionDraft(private val questions: List<ChatQuestion>) {
    val picked = mutableStateMapOf<Int, List<String>>()
    val direct = questions.size == 1 && !questions[0].multiple && !questions[0].optional
    val fields = questions.map { if (!direct && it.options.isEmpty()) TextFieldState() else null }

    val complete: Boolean
        get() = questions.indices.all { index ->
            questions[index].optional || (fields[index]?.text?.isNotBlank() ?: !picked[index].isNullOrEmpty())
        }

    fun answers(): ChatAnswer.Answers = ChatAnswer.Answers(
        questions.indices.map { index ->
            fields[index]?.let { listOf(it.text.toString().trim()) } ?: picked[index].orEmpty()
        }
    )
}

class SessionChat internal constructor(
    private val store: CanvasStore,
    val session: String,
    private val parent: CoroutineScope,
    private val unreadable: (String) -> Unit
) {
    val view: StateFlow<ChatView>
        field = MutableStateFlow(ChatView())

    private var revision = 0L
    private val writings = HashMap<String, ChatWriting>()
    private val forms = mutableMapOf<ChatAsk, QuestionDraft>()

    internal fun questions(ask: ChatAsk): QuestionDraft = forms.getOrPut(ask) {
        QuestionDraft((ask.body as AskBody.Question).questions)
    }

    fun writing(id: String): ChatWriting? = writings[id]

    internal val scope = CoroutineScope(parent.coroutineContext + SupervisorJob(parent.coroutineContext[Job]))
    internal val draft = TextFieldState()
    internal val submitted: SharedFlow<String>
        field = MutableSharedFlow<String>(extraBufferCapacity = 1)

    val attempt: StateFlow<Attempt?>
        field = MutableStateFlow(null)

    data class Attempt(val id: String, val words: String, val files: List<String>, val literal: Boolean = false) {
        fun saved(): List<String> = listOf(id, words, literal.toString()) + files

        companion object {
            fun of(saved: List<String>): Attempt? =
                if (saved.size < 3) null else Attempt(saved[0], saved[1], saved.drop(3), saved[2].toBoolean())
        }
    }

    private var restored = false
    private var expectedFiles by mutableStateOf(emptyList<String>())
    private var literalText by mutableStateOf<String?>(null)

    internal val literalDraft: Boolean get() = literalText != null && draft.text.toString().trim() == literalText

    internal val missingFiles: List<String>
        get() {
            if (expectedFiles.isEmpty()) return emptyList()
            val missing = expectedFiles.toMutableList()
            for (item in attachments.items) missing.remove(item.name)
            return missing
        }

    internal fun removeMissingFiles() {
        expectedFiles = emptyList()
        attempt.value = null
    }

    internal fun draftChanged(text: String) {
        if (literalText != null && text.trim() != literalText) literalText = null
        val previous = attempt.value ?: return
        if (!sending.value && text.trim() != previous.words) {
            attempt.value = null
            unsent.value = null
        }
    }

    internal fun restore(attempt: Attempt?, missingFiles: List<String> = emptyList()) {
        if (restored || !scope.isActive) return
        restored = true
        if (draft.text.isNotEmpty() || attachments.items.isNotEmpty() || this.attempt.value != null) {
            return
        }
        if (attempt != null) {
            draft.setTextAndPlaceCursorAtEnd(attempt.words)
            literalText = attempt.words.takeIf { attempt.literal }
            // SentFiles clears its private staging area at process start. Never reopen saved paths.
            expectedFiles = attempt.files
            this.attempt.value = attempt
        } else if (missingFiles.isNotEmpty()) {
            expectedFiles = missingFiles
        }
    }

    internal fun keep(words: String) {
        if (words.isNotEmpty() && scope.isActive) {
            val next = joinedWords(draft.text.toString(), words)
            draft.setTextAndPlaceCursorAtEnd(next)
            literalText = next.trim().takeIf { it.startsWith("/") }
        }
    }

    internal var focusDraft by mutableStateOf(false)

    fun write(words: String) {
        if (words.isEmpty() || !scope.isActive) return
        keep(words)
        focusDraft = true
    }

    internal val attachments = DraftAttachments({ sending.value }) {
        attempt.value = null
        unsent.value = null
        if (missingFiles.isEmpty()) expectedFiles = emptyList()
    }

    val sending: StateFlow<Boolean>
        field = MutableStateFlow(false)

    val unsent: StateFlow<String?>
        field = MutableStateFlow(null)

    private var link: DocumentLink? = null
    private var opening: Job? = null
    private var watchers = 0

    private var awaitsSnapshot = true

    private val openings = MutableStateFlow(0)

    suspend fun watch() {
        if (!scope.isActive) return
        watchers++
        try {
            while (true) {
                if (link == null) connect()
                val generation = openings.value
                openings.first { it != generation && link == null && view.value.failure == null }
            }
        } finally {
            release()
        }
    }

    internal fun close() {
        scope.cancel()
        disconnect()
        draft.clearText()
        forms.clear()
        removeMissingFiles()
        parent.launch(start = CoroutineStart.UNDISPATCHED) { attachments.discard(attachments.items) }
    }

    private fun release() {
        watchers--
        if (watchers == 0) disconnect()
    }

    internal fun releaseIdleHistory() {
        if (watchers != 0) return
        val previous = view.value
        val chat = previous.chat ?: return
        awaitsSnapshot = true
        writings.clear()
        // Only a matching question on the next snapshot may recover an unfinished answer.
        val asks = chat.asks.filter { it in forms || it.id in previous.answers || it.id in previous.unconfirmed }
        val retained = if (asks.isEmpty()) {
            null
        } else {
            ChatSnapshot(
                chat.destination,
                revision,
                ChatState.AWAY,
                facts = ChatFacts(),
                items = emptyList(),
                asks = asks
            )
        }
        view.value = previous.copy(chat = retained, linked = false)
    }

    private fun disconnect() {
        link?.close()
        link = null
        opening?.cancel()
        opening = null
        view.update { it.copy(linked = false) }
    }

    internal fun reopen() {
        if (watchers > 0 && link == null && view.value.canReopen && scope.isActive) connect()
    }

    private fun connect() {
        view.update { it.copy(failure = null, canReopen = false) }
        val next = store.link(session, KEY)
        link = next
        next.onFrame = { if (link === next) receive(it) }
        next.onNews = news@{ news ->
            if (link !== next) return@news
            when (news) {
                DocumentLink.News.Open -> {
                    awaitsSnapshot = true
                    view.update { it.copy(linked = false) }
                }

                is DocumentLink.News.Lost -> view.update { it.copy(linked = false, failure = news.reason) }

                DocumentLink.News.Closed -> {
                    val linked = view.value.linked
                    disconnect()
                    if (linked) {
                        openings.update { it + 1 }
                    } else {
                        view.update { it.copy(failure = it.failure ?: store.unavailable, canReopen = true) }
                    }
                }
            }
        }
        opening = scope.launch(start = CoroutineStart.UNDISPATCHED) {
            try {
                next.open()
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (failure: Exception) {
                if (link !== next) return@launch
                link = null
                next.close()
                view.update {
                    it.copy(linked = false, failure = failure.message ?: store.unavailable, canReopen = true)
                }
                openings.update { it + 1 }
            }
        }
    }

    suspend fun sendStandalone(text: String, promptFor: Pair<String, String>): Boolean = try {
        sendDirect(text, promptFor = promptFor)
        true
    } catch (_: RuntimeFailure) {
        false
    }

    suspend fun sendDirect(
        text: String,
        pictures: List<File> = emptyList(),
        files: List<File> = emptyList(),
        promptFor: Pair<String, String>? = null
    ) {
        val words = text.trim()
        if (!scope.isActive || (words.isEmpty() && pictures.isEmpty() && files.isEmpty())) throw RuntimeFailure("")
        watchers += 1
        try {
            if (link == null) {
                connect()
            }
            withTimeoutOrNull(8_000L) {
                view.first {
                    (it.linked && (promptFor == null || it.facts.agent != null)) || it.failure != null || link == null
                }
            }
            val current = view.value
            val pipe = link?.pipe
            val destination = current.chat?.destination ?: throw RuntimeFailure(current.failure.orEmpty())
            if (!current.canWrite || current.question != null || pipe == null ||
                (promptFor != null && current.facts.agent != promptFor.first)
            ) {
                throw RuntimeFailure(current.failure.orEmpty())
            }
            store.sendMessage(
                pipe,
                destination,
                UuidV7.generate(),
                words,
                pictures,
                files,
                promptFor,
                literal = promptFor == null && words.startsWith("/")
            )
        } finally {
            release()
        }
    }

    internal fun submit(target: ChatTarget?, spoken: String = ""): Boolean {
        val current = view.value
        if (!scope.isActive || sending.value || !current.canCompose || missingFiles.isNotEmpty() ||
            target == null || target != current.target
        ) {
            return false
        }
        val destination = target.destination
        val typed = draft.text.toString()
        val words = joinedWords(typed.trim(), spoken).trim()
        val question = target.question
        if (question != null) {
            if (words.isEmpty() || !answer(question, ChatAnswer.Deny(words))) return false
            submitted.tryEmit(destination)
            return true
        }
        val sent = attachments.items
        val pipe = link?.pipe ?: return false
        if ((words.isEmpty() && sent.isEmpty()) || attachments.preparing > 0) return false
        val files = sent.map { it.name }
        val message = attempt.value?.takeIf { it.words == words && it.files == files }
            ?: Attempt(UuidV7.generate(), words, files, (literalDraft || spoken.isNotEmpty()) && words.startsWith("/"))
        attempt.value = message
        sending.value = true
        unsent.value = null
        watchers++
        scope.launch(start = CoroutineStart.UNDISPATCHED) {
            try {
                store.sendMessage(
                    pipe,
                    destination,
                    message.id,
                    words,
                    sent.filterIsInstance<DraftPicture>().map { it.file },
                    sent.filterIsInstance<DraftFile>().map { it.file },
                    literal = message.literal
                )
                val currentText = draft.text
                if (typed.isNotEmpty() && currentText.startsWith(typed)) {
                    val space = currentText.getOrNull(typed.length) == ' ' &&
                        currentText.getOrNull(typed.length + 1)?.isWhitespace() != true
                    draft.edit { replace(0, if (space) typed.length + 1 else typed.length, "") }
                }
                attachments.discard(sent)
                submitted.tryEmit(destination)
            } catch (failure: RuntimeFailure) {
                if (spoken.isNotEmpty() && draft.text.toString() == typed) {
                    // A retry must contain exactly the words paired with the previous message ID.
                    draft.setTextAndPlaceCursorAtEnd(words)
                    literalText = words.takeIf { message.literal }
                } else {
                    keep(spoken)
                }
                if (draft.text.toString().trim() != message.words) attempt.value = null
                unsent.value = failure.message
            } finally {
                sending.value = false
                release()
            }
        }
        return true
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

    fun answer(ask: ChatAsk, answer: ChatAnswer): Boolean {
        val current = view.value
        if (!current.canCompose || current.question != ask) return false
        if (!request(ChatRequest.Answer(ask.id, answer))) {
            view.update { it.copy(unconfirmed = it.unconfirmed + (ask.id to answer)) }
            return false
        }
        if (answer is ChatAnswer.Deny && answer.text != null) draft.clearText()
        updateQuestions(
            current.copy(
                answers = current.answers + (ask.id to answer),
                unconfirmed = current.unconfirmed - ask.id
            )
        )
        return true
    }

    fun handOff(peer: ChatPeer): Boolean {
        val shown = view.value
        return shown.canWrite && peer in shown.peers && request(ChatRequest.HandOff(peer.terminal))
    }

    fun unqueue(queued: ChatQueued) {
        request(ChatRequest.Unqueue(queued.id))
    }

    fun stop() {
        if (view.value.working) request(ChatRequest.Stop)
    }

    fun askSettings() {
        if (view.value.canWrite) request(ChatRequest.Settings)
    }

    fun set(setting: ChatSetting, value: String) {
        val shown = view.value
        if (!shown.canWrite || setting.locked || setting !in shown.settings) return
        if (!request(ChatRequest.Set(setting.key, value))) return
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
    }

    private fun request(request: ChatRequest): Boolean {
        val shown = view.value
        val destination = shown.chat?.destination ?: return false
        if (!shown.linked) return false
        val frame = request.json(destination, revision).toString().encodeToByteArray()
        if (link?.send(frame) == true) return true
        awaitsSnapshot = true
        view.update { it.copy(linked = false) }
        return false
    }

    internal fun receive(bytes: ByteArray) {
        val frame = try {
            val read = RuntimeJson.decodeFromString(ChatFrame.serializer(), bytes.decodeToString())
            require(
                if (read.answerRejected == null) {
                    (read.snapshot == null) != (read.update == null)
                } else {
                    read.snapshot == null && read.update == null
                }
            ) { "Expected one chat frame" }
            read
        } catch (failure: IllegalArgumentException) {
            unreadable(failure.message.orEmpty())
            if (!awaitsSnapshot) renew()
            return
        }
        frame.answerRejected?.let { id ->
            if (awaitsSnapshot) return
            val previous = view.value
            val answer = previous.answers[id] ?: return
            updateQuestions(
                previous.copy(
                    answers = previous.answers - id,
                    unconfirmed = previous.unconfirmed + (id to answer)
                )
            )
            return
        }
        frame.snapshot?.let { snapshot ->
            awaitsSnapshot = false
            revision = snapshot.revision
            val previous = view.value
            follow(snapshot, previous.chat)
            val pending = if (previous.answers.isEmpty()) {
                previous.unconfirmed
            } else {
                previous.unconfirmed + previous.answers
            }
            updateQuestions(
                ChatView(chat = snapshot, linked = true, unconfirmed = previous.matching(pending, snapshot))
            )
            openings.update { it + 1 }
        }
        frame.update?.let { update ->
            val shown = view.value.chat
            if (awaitsSnapshot || shown == null || update.revision <= revision) return
            if (update.revision != revision + 1) {
                renew()
                return
            }
            if (grows(update)) {
                revision = update.revision
                return
            }
            val next = written(shown).applying(update) ?: return renew()
            revision = update.revision
            follow(next, shown)
            val previous = view.value
            if (shown.asks === next.asks && shown.destination == next.destination) {
                view.value = previous.copy(chat = next)
            } else {
                updateQuestions(
                    previous.copy(
                        chat = next,
                        answers = previous.matching(previous.answers, next),
                        unconfirmed = previous.matching(previous.unconfirmed, next)
                    )
                )
            }
        }
    }

    private fun grows(update: ChatUpdate): Boolean {
        for (change in update.changes) {
            if (change !is ChatChange.Writing || writings[change.id]?.text.isNullOrEmpty()) return false
        }
        for (change in update.changes) {
            if (change is ChatChange.Writing) {
                val writing = writings.getValue(change.id)
                if (change.clip == null) writing.append(change.text) else writing.set(change.appendTo(writing.text))
            }
        }
        return true
    }

    private fun written(chat: ChatSnapshot): ChatSnapshot {
        var items: MutableList<ChatItem>? = null
        for ((id, writing) in writings) {
            val index = chat.items.indexOfLast { it.id == id }
            val item = chat.items.getOrNull(index) ?: continue
            val body = when (val body = item.body) {
                is ChatBody.Text -> body.takeIf { it.text.length != writing.text.length }?.copy(text = writing.text)

                is ChatBody.Reasoning ->
                    body.takeIf { it.text.length != writing.text.length }?.copy(text = writing.text)

                is ChatBody.Tool -> body.takeIf { it.tool.liveText != writing.text }?.editText { writing.text }

                else -> null
            } ?: continue
            val changed = items ?: chat.items.toMutableList().also { items = it }
            changed[index] = item.copy(body = body)
        }
        return items?.let { chat.copy(items = it) } ?: chat
    }

    private fun follow(chat: ChatSnapshot, previous: ChatSnapshot?) {
        if (previous?.destination != chat.destination) writings.clear()
        val live = HashMap<String, String>()
        for (item in chat.items) {
            val words = when (val body = item.body) {
                is ChatBody.Text -> body.text.takeIf { body.live }
                is ChatBody.Reasoning -> body.text.takeIf { body.live }
                is ChatBody.Tool -> body.tool.liveText
                else -> null
            }
            if (words == null) live.remove(item.id) else live[item.id] = words
        }
        writings.keys.retainAll(live.keys)
        for ((id, words) in live) writings.getOrPut(id) { ChatWriting(words) }.set(words)
    }

    private fun renew() {
        awaitsSnapshot = true
        view.update { it.copy(linked = false) }
        link?.renewAfterLoss()
    }

    private fun ChatView.matching(replies: Map<String, ChatAnswer>, next: ChatSnapshot): Map<String, ChatAnswer> {
        if (replies.isEmpty() || chat?.destination != next.destination) return emptyMap()
        return replies.filterKeys { id -> next.asks.any { it.id == id && it in asks } }
    }

    private var recoveredDraft: String? = null

    private fun updateQuestions(next: ChatView) {
        val previous = view.value
        if (previous.chat?.destination != next.chat?.destination) {
            forms.clear()
        } else if (forms.isNotEmpty()) {
            forms.keys.retainAll(next.asks)
        }
        view.value = next
        val ask = next.question
        if (previous.question == ask && previous.chat?.destination == next.chat?.destination &&
            (ask == null || previous.unconfirmed[ask.id] == next.unconfirmed[ask.id])
        ) {
            return
        }
        if (recoveredDraft != null && draft.text.toString() == recoveredDraft) draft.clearText()
        recoveredDraft = null
        if (ask == null || draft.text.isNotEmpty()) return
        val words = (next.unconfirmed[ask.id] as? ChatAnswer.Deny)?.text ?: return
        recoveredDraft = words
        draft.setTextAndPlaceCursorAtEnd(words)
    }

    private companion object {
        const val KEY = "chat"
    }
}

private inline fun ChatBody.Tool.editText(edit: (String) -> String): ChatBody.Tool {
    val detail = when (val detail = tool.detail) {
        is ChatToolDetail.Plan -> detail.copy(text = edit(detail.text))
        is ChatToolDetail.Command -> detail.copy(output = edit(detail.output))
        else -> return this
    }
    return copy(tool = tool.copy(detail = detail))
}

private fun ChatChange.Writing.appendTo(previous: String): String {
    val words = previous + text
    val cut = clip ?: return words
    if (cut.head !in 0..words.length || cut.tail !in 0..(words.length - cut.head)) return previous
    return words.take(cut.head) + cut.separator + words.takeLast(cut.tail)
}

internal fun ChatSnapshot.applying(update: ChatUpdate): ChatSnapshot? {
    val items = items.toMutableList()
    var destination = destination
    var asks = asks
    var queued = queued
    var tasks = tasks
    var helpers = helpers
    var commands = commands
    var settings = settings
    var peers = peers
    var facts = facts
    var state = state
    var now = now
    for (change in update.changes) {
        when (change) {
            is ChatChange.Insert -> {
                if (change.index !in 0..items.size) return null
                items.addAll(change.index, change.items)
            }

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

            is ChatChange.ToolText -> {
                val index = items.indexOfLast { it.id == change.id }
                val item = items.getOrNull(index) ?: continue
                val body = item.body as? ChatBody.Tool ?: continue
                items[index] = item.copy(body = body.editText(change::appendTo))
            }

            is ChatChange.Remove -> items.removeAll { it.id == change.id }

            is ChatChange.Asks -> asks = change.asks

            is ChatChange.Queued -> queued = change.queued

            is ChatChange.Tasks -> tasks = change.tasks

            is ChatChange.Helpers -> helpers = change.helpers

            is ChatChange.Commands -> commands = change.commands

            is ChatChange.Settings -> settings = change.settings

            is ChatChange.Peers -> peers = change.peers

            is ChatChange.Facts -> facts = change.facts

            is ChatChange.State -> {
                state = change.state
                now = change.now
            }

            is ChatChange.Reset -> {
                destination = change.destination
                items.clear()
                asks = emptyList()
                tasks = emptyList()
                helpers = emptyList()
            }
        }
    }
    return copy(
        destination = destination,
        revision = update.revision,
        state = state,
        now = now,
        facts = facts,
        items = items,
        asks = asks,
        queued = queued,
        tasks = tasks,
        helpers = helpers,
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

    fun json(destination: String, revision: Long): JsonObject = when (this) {
        is HandOff -> fields("do" to "handOff", "destination" to destination, "terminal" to terminal)
        is Unqueue -> fields("do" to "unqueue", "id" to id)
        is Answer -> fields("do" to "answer", "ask" to ask, "answer" to answer.json())
        Stop -> fields("do" to "stop", "destination" to destination, "revision" to revision)
        Settings -> fields("do" to "settings", "destination" to destination)
        is Set -> fields("do" to "set", "destination" to destination, "key" to key, "value" to value)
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
