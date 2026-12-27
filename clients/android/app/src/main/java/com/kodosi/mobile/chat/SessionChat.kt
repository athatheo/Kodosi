package com.kodosi.mobile.chat

import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.graphics.ImageBitmap
import com.kodosi.mobile.chat.dock.DraftFile
import com.kodosi.mobile.chat.dock.DraftPicture
import com.kodosi.mobile.chat.draft.ChatDraft
import com.kodosi.mobile.chat.draft.MessageWords
import com.kodosi.mobile.chat.pictures.PictureKey
import com.kodosi.mobile.runtime.CommandSink
import com.kodosi.mobile.runtime.NotSent
import com.kodosi.mobile.runtime.PipeLink
import com.kodosi.mobile.runtime.RuntimeEventFaults
import com.kodosi.mobile.runtime.RuntimeFailure
import com.kodosi.mobile.runtime.RuntimeJson
import com.kodosi.mobile.talk.joinedWords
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

class SessionChat internal constructor(
    private val store: ChatStore,
    val session: String,
    parent: CoroutineScope,
    commands: CommandSink
) {
    internal val view: StateFlow<ChatView>
        field = MutableStateFlow(ChatView(messageBegun = ::messageBegun))

    private var revision = 0L
    private val writings = Writings()

    fun writing(id: String): ChatWriting? = writings[id]

    internal val scope = CoroutineScope(parent.coroutineContext + SupervisorJob(parent.coroutineContext[Job]))
    internal val draft = ChatDraft(commands, session, scope, parent) { view.value.destination }

    private fun messageBegun() = draft.writing || !draft.empty

    internal fun field(current: ChatView = view.value): TextFieldState =
        current.answering?.takeUnless { it.ask.body == AskBody.Terminal }?.field ?: draft.words

    /** The person wants to answer in words. A message that they began steps aside until the question is closed. */
    internal fun turnToQuestion() {
        val current = view.value
        if (!current.canTurnToQuestion) return
        val replies = current.replies.map { if (it === current.reply) it.copy(turnedTo = true) else it }
        view.value = current.copy(replies = replies)
    }

    internal val submitted: SharedFlow<String>
        field = MutableSharedFlow<String>(extraBufferCapacity = 1)

    internal fun savedMessage(): ChatDraft.Saved? = if (scope.isActive) draft.saved() else null

    internal fun restore(saved: ChatDraft.Saved?) {
        if (scope.isActive) draft.restore(saved, view.value.chat?.takeIf { view.value.linked })
    }

    internal fun keep(words: String, target: ChatTarget?) {
        if (target == null || words.isEmpty() || !scope.isActive) return
        when {
            !draft.holds(target) -> target.draftKey?.let { draft.append(words, it) }

            target.question != null && target == view.value.target -> {
                val input = field()
                input.setTextAndPlaceCursorAtEnd(joinedWords(input.text.toString(), words))
            }

            else -> draft.append(words)
        }
    }

    internal var focusDraft by mutableStateOf(false)

    fun write(words: String) {
        if (words.isEmpty() || !scope.isActive) return
        draft.append(words)
        focusDraft = view.value.answering == null
    }

    /** Adds words from elsewhere, such as the canvas, on a line of their own. */
    fun begin(words: String) {
        if (words.isEmpty() || !scope.isActive) return
        draft.line(words)
        focusDraft = view.value.answering == null
    }

    private var link: PipeLink? = null
    private var opening: Job? = null
    private var watchers = 0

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
        draft.close()
        view.value = ChatView()
    }

    private fun release() {
        watchers--
        if (watchers == 0) disconnect()
    }

    internal fun releaseIdleHistory() {
        if (watchers != 0) return
        val previous = view.value
        if (previous.chat == null) return
        writings.clear()
        view.value = previous.copy(chat = null, linked = false)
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
        val next = store.links.link(session, KEY)
        link = next
        next.onFrame = { if (link === next) receive(it) }
        next.onNews = news@{ news ->
            if (link !== next) return@news
            when (news) {
                PipeLink.News.Open -> view.update { it.copy(linked = false) }

                is PipeLink.News.Lost -> view.update { it.copy(linked = false, failure = news.reason) }

                is PipeLink.News.Closed -> {
                    disconnect()
                    // A session that left the list takes its chat with it. Only a link that failed to renew says so.
                    view.update {
                        if (news.failed) {
                            it.copy(failure = it.failure ?: store.unavailable, canReopen = true)
                        } else {
                            it.copy(failure = null)
                        }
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

    internal suspend fun sendShared(destination: String, text: String, pictures: List<File>, files: List<File>) {
        val pipe = link?.pipe
        if (pipe == null || !scope.isActive || draft.sending || view.value.messageDestination != destination) {
            throw NotSent(store.unavailable)
        }
        watchers++
        try {
            draft.hold {
                store.sendMessage(pipe, destination, null, MessageWords(text, literal = true), pictures, files)
            }
            submitted.tryEmit(destination)
        } finally {
            release()
        }
    }

    internal fun submit(target: ChatTarget?): Boolean {
        val current = view.value
        if (!scope.isActive || draft.sending || !current.canWrite || !current.canCompose ||
            target == null || target != current.target
        ) {
            return false
        }
        val destination = target.destination
        val question = target.question
        if (question != null) {
            val words = field(current).text.toString().trim()
            if (words.isEmpty() || !answer(question, ChatAnswer.Deny(words))) return false
            submitted.tryEmit(destination)
            return true
        }
        val pipe = link?.pipe ?: return false
        if (!draft.ready) return false
        watchers++
        scope.launch(start = CoroutineStart.UNDISPATCHED) {
            try {
                val sent = draft.send(target) { message, attached ->
                    store.sendMessage(
                        pipe,
                        destination,
                        target.draftKey,
                        message,
                        attached.filterIsInstance<DraftPicture>().map { it.file },
                        attached.filterIsInstance<DraftFile>().map { it.file }
                    )
                }
                if (sent) {
                    submitted.tryEmit(destination)
                    if (draft.holds(target) && draft.empty) turnToQuestion()
                }
            } finally {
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
        if (!current.canWrite || ask.body == AskBody.Terminal || current.question != ask) return false
        val sent = request(ChatRequest.Answer(ask.id, answer))
        val words = (answer as? ChatAnswer.Deny)?.text.orEmpty()
        val replies = current.replies.map { reply ->
            when {
                reply !== current.reply -> reply

                !sent -> reply.copy(state = ChatReply.State.UNCONFIRMED)

                // Only a denial carries the typed words. With any other answer they stay, for the message.
                words.isEmpty() -> reply.copy(submitted = "", state = ChatReply.State.SENT)

                else -> reply.copy(field = TextFieldState(words), submitted = words, state = ChatReply.State.SENT)
            }
        }
        view.update { it.copy(replies = replies) }
        return sent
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
        view.update { it.copy(linked = false) }
        return false
    }

    internal fun receive(bytes: ByteArray) {
        val frame = try {
            val read = RuntimeJson.decodeFromString(ChatFrame.serializer(), bytes.decodeToString())
            require(listOfNotNull(read.snapshot, read.update, read.answerRejected, read.draft).size == 1) {
                "Expected one chat frame"
            }
            read
        } catch (failure: IllegalArgumentException) {
            RuntimeEventFaults.unreadableChatFrame(failure.message.orEmpty())
            if (view.value.linked) renew()
            return
        }
        frame.draft?.let { draft.stored = it }
        frame.answerRejected?.let { id ->
            val current = view.value
            if (!current.linked) return
            val replies = current.replies.map {
                if (it.ask.id == id && it.state == ChatReply.State.SENT) {
                    it.copy(state = ChatReply.State.UNCONFIRMED)
                } else {
                    it
                }
            }
            view.value = current.copy(replies = replies)
            return
        }
        frame.snapshot?.let { snapshot ->
            revision = snapshot.revision
            follow(snapshot)
            updateQuestions(ChatView(chat = snapshot, linked = true, messageBegun = ::messageBegun), snapshot = true)
            openings.update { it + 1 }
        }
        frame.update?.let { update ->
            val shown = view.value.chat
            if (!view.value.linked || shown == null || update.revision <= revision) return
            if (update.revision != revision + 1) {
                renew()
                return
            }
            if (writings.grow(update)) {
                revision = update.revision
                return
            }
            val next = writings.into(shown).applying(update) ?: return renew()
            revision = update.revision
            follow(next)
            val previous = view.value
            if (shown.asks === next.asks && shown.destination == next.destination) {
                view.value = previous.copy(chat = next)
            } else {
                updateQuestions(previous.copy(chat = next))
            }
        }
    }

    private fun follow(chat: ChatSnapshot) {
        val previous = view.value
        if (previous.destination != chat.destination) {
            // A reset closes the old questions, even if it reopens the same saved conversation.
            if (draft.key != null) {
                previous.replies.forEach { it.unsent?.let(draft::append) }
            } else if (previous.destination != null) {
                // Until a provider supplies a key, attached files belong only to their original destination.
                draft.replaceAttachments()
            }
            writings.clear()
        }
        draft.follow(chat.facts.draftKey)
        draft.resume(chat)
        writings.follow(chat.items.mapNotNull { item -> item.body.growing?.let { item.id to it } }.toMap())
    }

    private fun renew() {
        view.update { it.copy(linked = false) }
        link?.renew()
    }

    private fun updateQuestions(next: ChatView, snapshot: Boolean = false) {
        val previous = view.value.takeIf { it.destination == next.chat?.destination }
        val replies = next.chat?.asks.orEmpty().map { ask ->
            val kept = previous?.replies?.firstOrNull { it.ask == ask }
            when {
                kept == null -> ChatReply(ask)
                snapshot && kept.state == ChatReply.State.SENT -> kept.copy(state = ChatReply.State.UNCONFIRMED)
                else -> kept
            }
        }
        // Unsent text from a closed question becomes the message.
        previous?.replies?.forEach { reply ->
            if (replies.none { it.ask == reply.ask }) reply.unsent?.let(draft::append)
        }
        view.value = next.copy(replies = replies, destination = next.chat?.destination)
    }

    private companion object {
        const val KEY = "chat"
    }
}
