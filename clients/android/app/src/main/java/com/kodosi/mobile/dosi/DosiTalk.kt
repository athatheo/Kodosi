package com.kodosi.mobile.dosi

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.os.Handler
import android.os.Looper
import android.speech.SpeechRecognizer
import android.util.Log
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import com.kodosi.mobile.BuildConfig.KODOSI_FFI_OK
import com.kodosi.mobile.runtime.CommandSink
import com.kodosi.mobile.runtime.RuntimeEvent
import com.kodosi.mobile.runtime.RuntimeHandle
import com.kodosi.mobile.runtime.RuntimeJson
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.runtime.string
import com.kodosi.mobile.talk.MessageReader
import com.kodosi.mobile.talk.SpeechAccount
import com.kodosi.mobile.talk.TalkNote
import com.kodosi.mobile.talk.speechAccount
import java.io.File
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonObject

private const val TAG = "Kodosi"

private const val WISH_MILLIS = 20_000L
private const val READY_MILLIS = 120_000L
private const val ENDING_MILLIS = 3_000L

@Stable
internal class DosiTalk(
    private val context: Context,
    private val commands: CommandSink,
    private val scope: CoroutineScope,
    private val notify: (String) -> Unit
) {
    enum class Phase { OFF, STARTING, ON }

    @Serializable
    enum class Turn { LISTENING, THINKING, SPEAKING }

    @Serializable
    data class Shown(val phase: Turn, val words: String, val heard: Boolean, val saying: String, val low: Boolean)

    var runtime: RuntimeHandle? = null

    var changed: () -> Unit = {}

    var phase by mutableStateOf(Phase.OFF)
        private set

    var computer by mutableStateOf<DosiComputer?>(null)
        private set

    var shown by mutableStateOf<Shown?>(null)
        private set

    var note by mutableStateOf<TalkNote?>(null)

    /** A wish from outside the page, such as from the tile. It waits until a talk can start, but not for long. */
    var wanted by mutableStateOf(false)
        private set
    private var wish: Job? = null

    fun want() {
        wish?.cancel()
        wanted = true
        wish = scope.launch {
            delay(WISH_MILLIS)
            wanted = false
        }
    }

    fun forgetWish() {
        wish?.cancel()
        wanted = false
    }

    val level: Float get() = sound?.level ?: 0f

    private val localAvailable = SpeechRecognizer.isOnDeviceRecognitionAvailable(context)
    val available: Boolean get() = localAvailable || context.speechAccount.state.enabled
    var usingSoniox by mutableStateOf(false)
        private set

    val permitted: Boolean
        get() = context.checkSelfPermission(Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED

    private val main = Handler(Looper.getMainLooper())

    private var words: DosiTalkWords? = null
    private var sound by mutableStateOf<DosiTalkSound?>(null)
    private var opening: Job? = null
    private var limit: Job? = null
    private var ending = false

    /** The runtime was asked to start, so it must hear when the talk ends. */
    private var asked = false

    fun start(computer: DosiComputer, names: List<String>) {
        val runtime = runtime ?: return
        if (phase != Phase.OFF) return
        val speech = context.speechAccount.active
        usingSoniox = speech != null
        MessageReader.stop()
        this.computer = computer
        phase = Phase.STARTING
        note = null
        changed()
        limit = scope.launch {
            delay(READY_MILLIS)
            Log.w(TAG, "Timed out starting a talk with Dosi.")
            fail(TalkNote.FAILED)
        }
        // The foreground notification must own a working Stop action before we open the microphone.
        opening = scope.launch(start = CoroutineStart.LAZY) {
            DosiTalkSound.awaitPreviousStop()
            val models = try {
                withContext(Dispatchers.IO) { TalkModels.folder(context, detectorOnly = speech != null) }
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (error: Exception) {
                Log.w(TAG, "The models of a talk with Dosi did not get ready.", error)
                fail(TalkNote.FAILED)
                return@launch
            }
            if (speech != null) {
                listen(runtime, computer, models, speech)
                return@launch
            }
            try {
                val recognizer = DosiTalkWords(
                    context,
                    words = runtime::talkWords,
                    listening = { listens -> if (listens) listen(runtime, computer, models) },
                    stopped = ::fail
                )
                words = recognizer
                recognizer.start(names)
            } catch (error: Exception) {
                Log.w(TAG, "The recognizer of a talk with Dosi could not start.", error)
                fail(TalkNote.FAILED)
            }
        }
        if (!DosiTalkService.start(context)) serviceFailed()
    }

    fun serviceReady() {
        if (phase == Phase.STARTING) opening?.start()
    }

    fun serviceFailed() {
        if (phase == Phase.OFF) return
        note = if (permitted) TalkNote.FAILED else TalkNote.MICROPHONE
        end()
    }

    fun end() {
        if (phase == Phase.OFF) return
        if (asked) commands.perform("talk.stop")
        close()
    }

    fun receive(event: RuntimeEvent) {
        when (event.type) {
            "talk.state" -> {
                if (phase != Phase.ON) return
                val next = (event["talk"] as? JsonObject)?.let {
                    RuntimeJson.decodeFromJsonElement(Shown.serializer(), it)
                }
                event.string("problem")?.let(notify)
                if (next == null) {
                    close()
                } else if (!ending) {
                    val phaseChanged = shown?.phase != next.phase
                    limit?.cancel()
                    shown = next
                    sound?.lower(next.low)
                    if (phaseChanged) DosiTalkService.refresh()
                }
            }

            "talk.finish" -> if (phase == Phase.ON && !ending && event.bool("last") == true) {
                words?.settle()
            }

            else -> event.untaken()
        }
    }

    private fun listen(runtime: RuntimeHandle, computer: DosiComputer, models: File, speech: Long? = null) {
        if (phase != Phase.STARTING || sound != null) return
        val recognizer = words
        if (recognizer == null && speech == null) return
        lateinit var device: DosiTalkSound
        device = DosiTalkSound(
            context,
            runtime,
            heard = { samples, count -> recognizer?.hear(samples, count) },
            lost = { main.post { if (sound === device) end() } }
        )
        if (!device.start()) {
            fail(TalkNote.FAILED)
            return
        }
        sound = device
        opening = scope.launch {
            try {
                val routed = device.routed()
                if (sound !== device) return@launch
                if (!routed) return@launch fail(TalkNote.FAILED)
                runtime.talkSpeaker = device.playback
                asked = true
                commands.request(
                    "talk.start",
                    fields(
                        "device" to computer.device,
                        "models" to models.path,
                        "speech" to speech,
                        "languages" to if (speech == null) emptyList() else SpeechAccount.languages()
                    )
                ) { phase = Phase.ON }
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (error: Exception) {
                if (sound !== device) return@launch
                end()
                error.localizedMessage?.let(notify)
            }
        }
    }

    private fun fail(why: TalkNote?) {
        if (phase == Phase.OFF || ending) return
        note = why
        if (phase == Phase.ON && commands.send("talk.stop", fields("cue" to true)) == KODOSI_FFI_OK) {
            ending = true
            limit?.cancel()
            limit = scope.launch {
                delay(ENDING_MILLIS)
                end()
            }
        } else {
            end()
        }
    }

    private fun close() {
        ending = false
        asked = false
        computer = null
        opening?.cancel()
        limit?.cancel()
        opening = null
        limit = null
        runtime?.talkSpeaker = null
        sound?.stop()
        sound = null
        words?.stop()
        words = null
        DosiTalkService.stop()
        val was = phase
        phase = Phase.OFF
        shown = null
        usingSoniox = false
        if (was != Phase.OFF) changed()
    }
}
