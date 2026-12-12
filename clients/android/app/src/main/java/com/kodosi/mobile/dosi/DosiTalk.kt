package com.kodosi.mobile.dosi

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.speech.SpeechRecognizer
import android.util.Log
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import com.kodosi.mobile.chat.TalkNote
import com.kodosi.mobile.runtime.CommandSink
import com.kodosi.mobile.runtime.Ffi
import com.kodosi.mobile.runtime.RuntimeEvent
import com.kodosi.mobile.runtime.RuntimeJson
import com.kodosi.mobile.runtime.TalkRuntime
import com.kodosi.mobile.runtime.UuidV7
import com.kodosi.mobile.runtime.fields
import java.io.File
import java.security.MessageDigest
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonObject

private const val TAG = "Kodosi"
private const val TICK_MILLIS = 100L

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
    enum class Turn {
        @SerialName("listening")
        LISTENING,

        @SerialName("thinking")
        THINKING,

        @SerialName("speaking")
        SPEAKING
    }

    @Serializable
    data class Shown(val phase: Turn, val words: String, val heard: Boolean, val saying: String, val low: Boolean)

    var runtime: TalkRuntime? = null

    var changed: () -> Unit = {}

    var phase by mutableStateOf(Phase.OFF)
        private set

    var computer by mutableStateOf<DosiComputer?>(null)
        private set

    var shown by mutableStateOf<Shown?>(null)
        private set

    var note by mutableStateOf<TalkNote?>(null)

    var level by mutableFloatStateOf(0f)
        private set

    val available: Boolean = SpeechRecognizer.isOnDeviceRecognitionAvailable(context)

    val permitted: Boolean
        get() = context.checkSelfPermission(Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED

    private val main = Handler(Looper.getMainLooper())

    private var words: DosiTalkWords? = null
    private var sound: DosiTalkSound? = null
    private var opening: Job? = null
    private var ticking: Job? = null
    private var startedAt = 0L
    private var ending = false
    private var endingAt = 0L
    private var startRequest: String? = null

    fun start(computer: DosiComputer, names: List<String>) {
        val runtime = runtime ?: return
        if (phase != Phase.OFF) return
        com.kodosi.mobile.chat.MessageReader.stop()
        this.computer = computer
        phase = Phase.STARTING
        note = null
        changed()
        DosiTalkService.start(context)
        startedAt = SystemClock.uptimeMillis()
        ticking = scope.launch {
            while (true) {
                delay(TICK_MILLIS)
                tick()
            }
        }
        opening = scope.launch {
            DosiTalkSound.awaitPreviousStop()
            val models = try {
                withContext(Dispatchers.IO) { TalkModels.folder(context) }
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (error: Exception) {
                Log.w(TAG, "The models of a talk with Dosi did not get ready.", error)
                fail(TalkNote.FAILED)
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
    }

    fun end() {
        if (phase == Phase.OFF) return
        commands.perform("talk.stop")
        close()
    }

    fun receive(event: RuntimeEvent) {
        when (event.type) {
            "talk.result" -> {
                // The first state can arrive in this batch before the awaiting coroutine resumes.
                val id = startRequest ?: return
                if (event.string("operation") == "talk.start" && event.string("requestId") == id) {
                    startRequest = null
                    phase = Phase.ON
                }
            }

            "talk.state" -> {
                if (phase != Phase.ON) return
                val next = (event["talk"] as? JsonObject)?.let {
                    RuntimeJson.decodeFromJsonElement(Shown.serializer(), it)
                }
                event.string("problem")?.let(notify)
                if (next == null) {
                    close()
                } else if (!ending) {
                    shown = next
                    sound?.lower(next.low)
                    DosiTalkService.show(next.phase)
                }
            }

            // The recognizer ends its session to settle its words, so it does that only for the last ones.
            "talk.finish" -> if (phase == Phase.ON && !ending && event.bool("last") == true) {
                words?.settle(SystemClock.uptimeMillis())
            }
        }
    }

    private fun listen(runtime: TalkRuntime, computer: DosiComputer, models: File) {
        if (phase != Phase.STARTING || sound != null) return
        val recognizer = words ?: return
        val device = DosiTalkSound(
            context,
            runtime,
            heard = recognizer::hear,
            lost = { main.post { if (words === recognizer) end() } }
        )
        if (!device.start()) {
            fail(TalkNote.FAILED)
            return
        }
        sound = device
        runtime.talkSpeaker = device
        opening = scope.launch {
            try {
                device.routed()
                if (sound !== device) return@launch
                val id = UuidV7.generate()
                startRequest = id
                commands.request(
                    "talk.start",
                    fields("requestId" to id, "device" to computer.device, "models" to models.path)
                )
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
        // The person can be away from the screen, so they hear the end of a talk that stops by itself.
        if (phase == Phase.ON && commands.send("talk.stop", fields("cue" to true)) == Ffi.OK) {
            ending = true
            endingAt = SystemClock.uptimeMillis()
        } else {
            end()
        }
    }

    private fun close() {
        ending = false
        endingAt = 0L
        startRequest = null
        computer = null
        opening?.cancel()
        ticking?.cancel()
        opening = null
        ticking = null
        runtime?.talkSpeaker = null
        sound?.stop()
        sound = null
        words?.stop()
        words = null
        DosiTalkService.stop()
        val was = phase
        phase = Phase.OFF
        shown = null
        level = 0f
        if (was != Phase.OFF) changed()
    }

    private fun tick() {
        val now = SystemClock.uptimeMillis()
        words?.tick(now)
        level = sound?.level ?: 0f
        if (ending && now - endingAt >= ENDING_MILLIS) {
            end()
            return
        }
        if (shown == null && !ending && now - startedAt >= READY_MILLIS) {
            Log.w(TAG, "A talk with Dosi stopped, as it did not get ready in time.")
            fail(TalkNote.FAILED)
        }
    }
}

private object TalkModels {
    private const val PACKED = "talk"
    private const val PIN = "TalkModels.lock"

    @Synchronized
    fun folder(context: Context): File {
        val root = File(context.noBackupFilesDir, "talk-models")
        val pin = context.assets.open("$PACKED/$PIN").use { it.readBytes() }
        val digest = MessageDigest.getInstance("SHA-256").digest(pin).take(8).joinToString("") { "%02x".format(it) }
        val folder = File(root, digest)
        if (folder.isDirectory) return folder
        root.deleteRecursively()
        val partial = File(root, "$digest.partial")
        check(partial.mkdirs())
        for (name in context.assets.list(PACKED).orEmpty()) {
            context.assets.open("$PACKED/$name").use { packed ->
                File(partial, name).outputStream().use(packed::copyTo)
            }
        }
        check(partial.renameTo(folder))
        return folder
    }
}
