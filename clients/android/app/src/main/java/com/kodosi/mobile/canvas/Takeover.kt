package com.kodosi.mobile.canvas

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.os.SystemClock
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.chat.MessageReader
import com.kodosi.mobile.chat.SpeechHearing
import com.kodosi.mobile.chat.TalkNote
import com.kodosi.mobile.chat.TalkVoice
import com.kodosi.mobile.chat.fullScaleDecibels
import com.kodosi.mobile.dosi.DosiTalk
import com.kodosi.mobile.runtime.RuntimeJson
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.serialization.json.encodeToJsonElement

private const val FRESH_MS = 8_000L
private const val PAUSE_MS = 350L
private val spaces = Regex("\\s+")

private fun normalized(words: String) =
    words.lowercase().trim { it.isWhitespace() || it in ".!。！" }.replace(spaces, " ")

internal suspend fun DesktopState.liveChoice(infer: suspend (String) -> String?): DesktopState.Control? {
    val basis = controls.firstOrNull()?.reference ?: return null
    val reference = choice ?: if (target != null) infer(basis) else null
    return controls.singleOrNull { it.reference == reference }
}

internal class Takeover(
    private val context: Context,
    private val model: AppModel,
    private val control: DesktopControl,
    private val grant: LiveTurn,
    private val feed: ScreenFeed,
    private val scope: CoroutineScope
) : SpeechHearing.Hears {
    var status by mutableStateOf("")
        private set
    var level by mutableFloatStateOf(0f)
        private set
    var listening by mutableStateOf(false)
        private set
    var checking by mutableStateOf(false)
        private set
    private val hearing = SpeechHearing(context, this)
    private val detector = TalkVoice()
    private var ended = false
    private var microphone = false
    private var lastWord = 0L
    private var onset: Long? = null
    private var lastSound = 0L
    private var settling: Long? = null
    private var interrupted = false
    private var partial = false
    private var turn = 0
    private var decision: Job? = null
    private var press: Job? = null
    private val stop = context.getString(R.string.control_stop)
    private val cancelWord = context.getString(R.string.cancel)
    private var last: DesktopState.Control? = null

    private fun available() = !ended && model.isInFront && !model.lock.locked.value && control.canDirect(grant) &&
        feed.live.value && feed.picture.value && feed.away.value == null &&
        feed.access.value?.screen != false && feed.access.value?.input != false

    private fun canListen() = available() && model.dosiTalk.phase == DosiTalk.Phase.OFF &&
        context.checkSelfPermission(Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED

    suspend fun listen() {
        if (microphone || !canListen()) return
        microphone = true
        status = context.getString(R.string.talk_getting_ready)
        val lost = scope.launch {
            feed.live.first { !it }
            mute()
        }
        try {
            MessageReader.stop()
            hearing.hints = listOf(stop, cancelWord)
            lastWord = SystemClock.uptimeMillis()
            hearing.start()
            while (microphone && canListen()) {
                delay(60)
                val now = SystemClock.uptimeMillis()
                if (now - lastWord >= if (listening) 120_000L else 15_000L) break
                hearing.tick(now)
                tick(now)
            }
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (_: Exception) {
            model.notify(context.getString(R.string.talk_failed))
        } finally {
            lost.cancel()
            mute()
        }
    }

    fun end() {
        if (ended) return
        ended = true
        mute()
        press?.cancel()
        if (control.takeover.value === grant) control.endTakeover()
    }

    fun mute() {
        microphone = false
        interrupt()
        listening = false
        hearing.stop()
        discard()
        status = ""
    }

    private fun interrupt() {
        turn++
        decision?.cancel()
        checking = false
    }

    fun editing() {
        if (!checking) return
        interrupt()
        status = ""
    }

    fun cancel() {
        interrupt()
        last = null
        status = ""
        decision = scope.launch {
            press?.join()
            if (!available()) return@launch
            try {
                control.liveRequest(grant, "liveRead")
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (_: Exception) {
                uncertain()
            }
        }
    }

    override fun stopped(note: TalkNote?) {
        val reason = when (note) {
            TalkNote.MICROPHONE -> R.string.talk_allow_microphone
            TalkNote.UNAVAILABLE -> R.string.talk_unavailable
            TalkNote.FAILED -> R.string.talk_failed
            null -> null
        }
        if (reason != null) model.notify(context.getString(reason))
        mute()
    }

    override fun listening(listens: Boolean) {
        listening = listens
        if (!listens) {
            interrupt()
            discard()
        }
        status = context.getString(if (listens) R.string.talk_listening else R.string.talk_getting_ready)
    }

    override fun level(rmsdB: Float) {
        level = ((rmsdB + 2f) / 12f).coerceIn(0f, 1f)
        if (detector.hears(rmsdB.fullScaleDecibels(), SystemClock.uptimeMillis())) began()
    }

    override fun quiet() {
        level = 0f
    }

    override fun began() {
        if (!listening || ended) return
        lastSound = SystemClock.uptimeMillis()
        if (settling != null) interrupted = true
        if (onset != null) return
        onset = lastSound
        interrupt()
        status = context.getString(R.string.talk_listening)
    }

    override fun partial(words: String) {
        if (!listening || words.isBlank()) return
        if (onset == null) began()
        if (settling == null) lastSound = SystemClock.uptimeMillis()
        partial = true
        status = words
    }

    private fun discard() {
        onset = null
        partial = false
        interrupted = false
        settling = null
        status = context.getString(R.string.talk_listening)
    }

    override fun sessionEnded(words: String?) {
        if (words != null) return segment(words)
        if (onset != null) discard()
    }

    private fun tick(now: Long) {
        val start = onset ?: return
        val flushed = settling
        if (interrupted || now - start >= FRESH_MS || (flushed != null && now - flushed >= 1_500L)) {
            discard()
            // A late final from this recognizer must not become a new command.
            hearing.restart()
        } else if (partial && flushed == null && now - lastSound >= PAUSE_MS) {
            settling = now
            hearing.flush()
        }
    }

    override fun segment(words: String) {
        if (!listening || !canListen()) return
        val now = SystemClock.uptimeMillis()
        val start = onset ?: return
        val late = interrupted || settling?.let { now - it >= 1_500L } == true
        discard()
        if (late || now - start >= FRESH_MS || words.none(Char::isLetterOrDigit) ||
            words.encodeToByteArray().size > 512 || words.any(Char::isISOControl)
        ) {
            return
        }
        lastWord = now
        submit(words, now)
    }

    fun submit(words: String, spokenAt: Long? = null) {
        if (!available() || words.isBlank() || words.encodeToByteArray().size > 512 ||
            words.any(Char::isISOControl)
        ) {
            return
        }
        interrupt()
        when (normalized(words)) {
            "stop control", normalized(stop) -> return control.stop()
            "stop", "cancel", "clear", normalized(cancelWord) -> return cancel()
        }
        val expected = turn
        checking = true
        decision = scope.launch {
            try {
                resolve(words.trim(), spokenAt)
                press?.join()
            } finally {
                if (expected == turn) checking = false
            }
        }
    }

    private suspend fun resolve(words: String, spokenAt: Long?) {
        status = context.getString(R.string.checking_wake)
        val expires = (spokenAt ?: SystemClock.uptimeMillis()) + FRESH_MS
        fun fresh() = available() && SystemClock.uptimeMillis() < expires
        try {
            // A submitted press is not replayable. Wait for its receipt before reading again.
            press?.join()
            if (!fresh()) return uncertain()
            val read = control.liveRequest(
                grant,
                "liveRead",
                "words" to words,
                "previous" to last?.let { RuntimeJson.encodeToJsonElement(it) }
            )
            // Let the read cover the quiet period; no model call or input before it ends.
            if (spokenAt != null) delay(spokenAt + PAUSE_MS - SystemClock.uptimeMillis())
            if (!fresh() || (read.result != null && read.result != "observed")) return uncertain()
            val choice = read.liveChoice { basis ->
                if (!fresh()) return@liveChoice null
                val reply = control.liveRequest(grant, "liveChoose", "basis" to basis)
                reply.choice.takeIf { reply.result == null || reply.result == "observed" }
            }
            if (!fresh()) return uncertain()
            if (choice == null) {
                status = context.getString(R.string.takeover_no_match)
                return
            }
            send(choice, expires)
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (_: Exception) {
            uncertain()
        }
    }

    private fun send(button: DesktopState.Control, expires: Long) {
        val expected = turn
        status = context.getString(R.string.checking_wake)
        press = scope.launch {
            if (expected != turn || !available()) return@launch
            if (SystemClock.uptimeMillis() >= expires) return@launch uncertain()
            val receipt = try {
                control.liveRequest(grant, "liveAct", "reference" to button.reference)
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (_: Exception) {
                null
            }
            if (expected != turn || !available()) return@launch
            val result = when (receipt?.result) {
                "pointed" -> R.string.control_pointing
                "sent" -> R.string.control_sent
                "verified", "unchanged" -> R.string.verified
                else -> return@launch uncertain()
            }
            last = button
            status = "${context.getString(result)} · ${button.label}"
        }
    }

    private fun uncertain() {
        last = null
        status = context.getString(R.string.control_uncertain)
    }
}
