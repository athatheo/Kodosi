package com.kodosi.mobile.chat

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.os.SystemClock
import android.speech.SpeechRecognizer
import android.util.Log
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import androidx.lifecycle.compose.LifecycleStartEffect
import com.kodosi.mobile.sessions.RuntimeSession
import com.kodosi.mobile.sessions.agentLabel
import com.kodosi.mobile.ui.RuntimePermission
import com.kodosi.mobile.ui.appPreferences
import com.kodosi.mobile.ui.rememberRuntimePermission
import kotlinx.coroutines.delay

private const val TICK_MILLIS = 100L

private const val TAG = "Kodosi"

@Stable
internal class ChatTalk(
    private val context: Context,
    private val submit: (String) -> Boolean,
    private val keep: (String) -> Unit,
    private val asking: Boolean
) {
    var on by mutableStateOf(false)
        private set

    var listening by mutableStateOf(false)
        private set

    var words by mutableStateOf(HeardWords())
        private set

    var quietSince by mutableStateOf<Long?>(null)
        private set

    var sendAsked by mutableStateOf<Long?>(null)
        private set

    var note by mutableStateOf<TalkNote?>(null)

    var level by mutableFloatStateOf(0f)
        private set

    var hints: List<String>
        get() = hearing.hints
        set(value) {
            hearing.hints = value
        }

    private val localAvailable = SpeechRecognizer.isOnDeviceRecognitionAvailable(context)
    val recognizes: Boolean get() = localAvailable || context.speechAccount.state.enabled

    val permitted: Boolean
        get() = context.checkSelfPermission(Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED

    private var turn = TalkTurn(0L)
    private val hearing = SpeechHearing(context, Heard())
    private var cloud: SonioxHearing? = null
    val usingSoniox: Boolean get() = cloud != null

    fun start() {
        if (on) return
        MessageReader.stop()
        on = true
        listening = false
        note = null
        turn = TalkTurn(SystemClock.uptimeMillis())
        publish()
        val speech = context.speechAccount
        val revision = speech.active
        if (revision == null) {
            hearing.start()
        } else {
            val input = SonioxHearing(speech, revision, Heard())
            cloud = input
            input.start()
        }
    }

    fun end() {
        if (on) finish(null, turn.takeUnsent())
    }

    fun send() {
        if (!listening || turn.sendAsked != null) return
        val step = turn.askToSend(SystemClock.uptimeMillis(), asking)
        apply(step)
        if (step == TalkTurn.Step.Wait && turn.sendAsked != null) flush()
    }

    private fun flush() = cloud?.flush() ?: hearing.flush()

    fun tick() {
        val now = SystemClock.uptimeMillis()
        if (cloud == null) hearing.tick(now)
        val askedBefore = turn.sendAsked
        val step = turn.tick(now, asking)
        apply(step)
        if (step == TalkTurn.Step.Wait && askedBefore == null && turn.sendAsked != null) flush()
    }

    private fun apply(step: TalkTurn.Step) {
        publish()
        when (step) {
            TalkTurn.Step.Wait -> Unit

            is TalkTurn.Step.Send -> if (!submit(step.message)) finish(null, step.message)

            TalkTurn.Step.End -> if (listening) {
                end()
            } else {
                Log.w(TAG, "Talk mode stopped, as speech recognition did not get ready in time.")
                finish(TalkNote.FAILED, turn.takeUnsent())
            }
        }
    }

    private fun publish() {
        words = turn.words
        quietSince = turn.quietSince
        sendAsked = turn.sendAsked
    }

    private fun finish(why: TalkNote?, unsent: String) {
        cloud?.stop() ?: hearing.stop()
        cloud = null
        on = false
        listening = false
        level = 0f
        note = why
        publish()
        if (unsent.isNotEmpty()) keep(unsent)
    }

    private inner class Heard : SpeechHearing.Hears {
        override fun listening(listens: Boolean) {
            listening = listens
            if (!listens) return
            turn = TalkTurn(SystemClock.uptimeMillis(), requireFinal = cloud != null)
            publish()
        }

        override fun level(rmsdB: Float) {
            level = ((rmsdB + 2f) / 12f).coerceIn(0f, 1f)
            turn.sound(rmsdB.fullScaleDecibels(), SystemClock.uptimeMillis())
            quietSince = turn.quietSince
        }

        override fun quiet() {
            level = 0f
        }

        override fun partial(words: String) = apply(turn.hearing(words, SystemClock.uptimeMillis(), asking))

        override fun segment(words: String) = apply(turn.settling(words, SystemClock.uptimeMillis(), asking))

        override fun sessionEnded(words: String?) {
            val now = SystemClock.uptimeMillis()
            apply(if (words == null) turn.stopping(now, asking) else turn.settling(words, now, asking))
        }

        override fun stopped(note: TalkNote?) = finish(note, turn.takeUnsent())
    }
}

@Composable
private fun talkHints(session: RuntimeSession, folder: String?): List<String> = listOfNotNull(
    agentLabel(session.agent),
    session.name,
    folder?.trimEnd('/', '\\')?.substringAfterLast('/')?.substringAfterLast('\\'),
    session.projectName
).map { it.replace(NAME_SEPARATORS, " ").trim() }.filter { it.isNotEmpty() }.distinct()

private val NAME_SEPARATORS = Regex("""[-_./\\]+""")

@Composable
internal fun rememberChatTalk(chat: SessionChat, session: RuntimeSession, view: ChatView): ChatTalk {
    val context = LocalContext.current
    val target = view.target
    val talk = remember(chat, target) {
        ChatTalk(context, { chat.submit(target, it) }, chat::keep, asking = target?.question != null)
    }
    val hints = talkHints(session, view.facts.folder)
    SideEffect { talk.hints = hints }
    LifecycleStartEffect(talk) { onStopOrDispose { talk.end() } }
    LaunchedEffect(talk, talk.on) { if (talk.on) chat.watch() }
    val writable = view.canCompose
    SideEffect(talk, writable) { if (!writable) talk.end() }
    LaunchedEffect(talk, talk.on) {
        while (talk.on) {
            delay(TICK_MILLIS)
            talk.tick()
        }
    }
    return talk
}

internal class TalkStart(val microphone: RuntimePermission, private val run: () -> Unit) {
    operator fun invoke() = run()
}

@Composable
internal fun rememberTalkStart(permitted: () -> Boolean, denied: () -> Unit, start: () -> Unit): TalkStart {
    val context = LocalContext.current
    val preferences = remember(context) { appPreferences(context) }
    val microphone = rememberRuntimePermission(Manifest.permission.RECORD_AUDIO, preferences) { granted ->
        if (granted) start() else denied()
    }
    return TalkStart(microphone) {
        if (permitted() || microphone.granted) start() else microphone.request()
    }
}
