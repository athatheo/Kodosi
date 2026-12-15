package com.kodosi.mobile.dosi

import android.annotation.SuppressLint
import android.content.Context
import android.media.AudioAttributes
import android.media.AudioDeviceCallback
import android.media.AudioDeviceInfo
import android.media.AudioFocusRequest
import android.media.AudioFormat
import android.media.AudioManager
import android.media.AudioRecord
import android.media.AudioTimestamp
import android.media.AudioTrack
import android.media.MediaRecorder
import android.media.audiofx.AcousticEchoCanceler
import android.media.audiofx.NoiseSuppressor
import android.os.PowerManager
import android.os.Process
import android.util.Log
import com.kodosi.mobile.runtime.Ffi
import com.kodosi.mobile.runtime.TalkRuntime
import com.kodosi.mobile.runtime.TalkSpeaker
import kotlin.concurrent.thread
import kotlin.coroutines.resume
import kotlin.math.log10
import kotlin.math.sqrt
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withTimeoutOrNull

private const val TAG = "Kodosi"

private const val HEARD_SAMPLES = Ffi.TALK_MICROPHONE_RATE / 50

private const val PLAYING_MILLIS = 5L
private const val LOW_VOLUME = 0.25f
private const val NANOS_IN_SECOND = 1_000_000_000L

private const val AWAKE_MILLIS = 4 * 60 * 60 * 1_000L

private const val FRESH_NANOS = NANOS_IN_SECOND / 2

private const val ROUTE_MILLIS = 3_000L
private const val JOIN_MILLIS = 500L

internal class DosiTalkSound(
    private val context: Context,
    private val runtime: TalkRuntime,
    private val heard: (sound: ShortArray, count: Int) -> Unit,
    private val lost: () -> Unit
) : TalkSpeaker {
    @Volatile
    var level = 0f
        private set

    private val audio = context.getSystemService(AudioManager::class.java)
    private val playback = TalkPlayback()
    private val voice = AudioAttributes.Builder()
        .setUsage(AudioAttributes.USAGE_VOICE_COMMUNICATION)
        .setContentType(AudioAttributes.CONTENT_TYPE_SPEECH)
        .build()
    private val focus = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN_TRANSIENT)
        .setAudioAttributes(voice)
        .setOnAudioFocusChangeListener { change ->
            if (change == AudioManager.AUDIOFOCUS_LOSS || change == AudioManager.AUDIOFOCUS_LOSS_TRANSIENT) lost()
        }
        .build()

    @Volatile
    private var running = false
    private var worn: AudioDeviceInfo? = null
    private val awake = context.getSystemService(PowerManager::class.java)
        .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "kodosi:talk")
    private var microphone: AudioRecord? = null
    private var loudspeaker: AudioTrack? = null
    private var echo: AcousticEchoCanceler? = null
    private var noise: NoiseSuppressor? = null
    private var threads = emptyList<Thread>()

    fun start(): Boolean {
        if (audio.requestAudioFocus(focus) != AudioManager.AUDIOFOCUS_REQUEST_GRANTED) return false
        return try {
            open()
            true
        } catch (error: RuntimeException) {
            Log.w(TAG, "The audio of a talk with Dosi could not start.", error)
            stop()
            false
        }
    }

    @SuppressLint("MissingPermission")
    private fun open() {
        audio.mode = AudioManager.MODE_IN_COMMUNICATION
        check(route())
        val heardFormat = AudioFormat.Builder()
            .setSampleRate(Ffi.TALK_MICROPHONE_RATE)
            .setChannelMask(AudioFormat.CHANNEL_IN_MONO)
            .setEncoding(AudioFormat.ENCODING_PCM_16BIT)
            .build()
        val saidFormat = AudioFormat.Builder()
            .setSampleRate(Ffi.TALK_VOICE_RATE)
            .setChannelMask(AudioFormat.CHANNEL_OUT_MONO)
            .setEncoding(AudioFormat.ENCODING_PCM_FLOAT)
            .build()
        val record = AudioRecord.Builder()
            .setAudioSource(MediaRecorder.AudioSource.VOICE_COMMUNICATION)
            .setAudioFormat(heardFormat)
            .setBufferSizeInBytes(
                maxOf(
                    AudioRecord.getMinBufferSize(
                        Ffi.TALK_MICROPHONE_RATE,
                        AudioFormat.CHANNEL_IN_MONO,
                        AudioFormat.ENCODING_PCM_16BIT
                    ),
                    HEARD_SAMPLES * Short.SIZE_BYTES * 8
                )
            )
            .build()
        microphone = record
        check(record.state == AudioRecord.STATE_INITIALIZED)
        val track = AudioTrack.Builder()
            .setAudioAttributes(voice)
            .setAudioFormat(saidFormat)
            .setTransferMode(AudioTrack.MODE_STREAM)
            .setBufferSizeInBytes(
                maxOf(
                    AudioTrack.getMinBufferSize(
                        Ffi.TALK_VOICE_RATE,
                        AudioFormat.CHANNEL_OUT_MONO,
                        AudioFormat.ENCODING_PCM_FLOAT
                    ),
                    Ffi.TALK_VOICE_RATE / 4 * Float.SIZE_BYTES
                )
            )
            .build()
        loudspeaker = track
        check(track.state == AudioTrack.STATE_INITIALIZED)
        // By itself the system waits for a full buffer before the first sound.
        track.startThresholdInFrames = Ffi.TALK_VOICE_RATE / 50
        if (AcousticEchoCanceler.isAvailable()) {
            echo = AcousticEchoCanceler.create(record.audioSessionId)?.also { it.enabled = true }
        }
        if (NoiseSuppressor.isAvailable()) {
            noise = NoiseSuppressor.create(record.audioSessionId)?.also { it.enabled = true }
        }
        record.startRecording()
        track.play()
        running = true
        audio.registerAudioDeviceCallback(devices, null)
        awake.acquire(AWAKE_MILLIS)
        threads = listOf(
            audioThread("kodosi-talk-microphone") { hear(record) },
            audioThread("kodosi-talk-loudspeaker") { play(track) }
        )
    }

    private fun audioThread(name: String, work: () -> Unit): Thread = thread(name = name) {
        try {
            Process.setThreadPriority(Process.THREAD_PRIORITY_URGENT_AUDIO)
            work()
        } catch (error: RuntimeException) {
            if (running) {
                Log.w(TAG, "A talk with Dosi lost its audio.", error)
                lost()
            }
        }
    }

    // A Bluetooth headset takes a moment to carry the talk, and the first sound must not come before it.
    suspend fun routed(): Boolean {
        val device = worn ?: return true
        if (audio.communicationDevice?.id == device.id) return true
        withTimeoutOrNull(ROUTE_MILLIS) {
            var registered: AudioManager.OnCommunicationDeviceChangedListener? = null
            try {
                suspendCancellableCoroutine<Unit> { continuation ->
                    val listener = AudioManager.OnCommunicationDeviceChangedListener { active ->
                        if (active?.id == device.id && continuation.isActive) {
                            continuation.resume(Unit)
                        }
                    }
                    registered = listener
                    audio.addOnCommunicationDeviceChangedListener(context.mainExecutor, listener)
                    if (audio.communicationDevice?.id == device.id && continuation.isActive) {
                        continuation.resume(Unit)
                    }
                }
            } finally {
                registered?.let(audio::removeOnCommunicationDeviceChangedListener)
            }
        }
        return audio.communicationDevice?.id == device.id
    }

    private inline fun cleanUp(action: () -> Unit) {
        try {
            action()
        } catch (error: RuntimeException) {
            Log.w(TAG, "Could not finish releasing a Dosi audio resource.", error)
        }
    }

    private fun resetRoute() {
        cleanUp { audio.clearCommunicationDevice() }
        cleanUp { audio.mode = AudioManager.MODE_NORMAL }
        cleanUp { audio.abandonAudioFocusRequest(focus) }
    }

    fun stop() {
        running = false
        playback.close()
        val stoppingThreads = threads
        val stoppingEcho = echo
        val stoppingNoise = noise
        val stoppingMic = microphone
        val stoppingTrack = loudspeaker
        threads = emptyList()
        echo = null
        noise = null
        microphone = null
        loudspeaker = null
        // The thread of the microphone waits for sound until the microphone stops.
        cleanUp { stoppingMic?.stop() }
        cleanUp { stoppingTrack?.let(::discardAudio) }
        level = 0f
        cleanUp { audio.unregisterAudioDeviceCallback(devices) }
        cleanUp { if (awake.isHeld) awake.release() }
        worn = null
        if (stoppingThreads.isNotEmpty() || stoppingEcho != null || stoppingNoise != null ||
            stoppingMic != null || stoppingTrack != null
        ) {
            val done = CompletableDeferred<Unit>()
            lastStop = done
            thread(name = "kodosi-talk-stop", isDaemon = true) {
                try {
                    try {
                        stoppingThreads.forEach { it.join(JOIN_MILLIS) }
                    } catch (_: InterruptedException) {
                        Thread.currentThread().interrupt()
                    }
                    cleanUp { stoppingEcho?.release() }
                    cleanUp { stoppingNoise?.release() }
                    cleanUp { stoppingMic?.release() }
                    cleanUp { stoppingTrack?.release() }
                    resetRoute()
                } finally {
                    done.complete(Unit)
                }
            }
        } else {
            resetRoute()
        }
    }

    fun lower(low: Boolean) {
        loudspeaker?.setVolume(if (low) LOW_VOLUME else 1f)
    }

    override fun sound(wave: Long, sentence: Long, samples: FloatArray) = playback.sound(wave, sentence, samples)

    override fun ended(wave: Long, sentence: Long) = playback.ended(wave, sentence)

    override fun hush(wave: Long) = playback.hush(wave)

    private fun route(): Boolean {
        val devices = audio.availableCommunicationDevices
        val headset = devices.firstOrNull { it.type in WORN }
        val chosen = headset ?: devices.firstOrNull { it.type == AudioDeviceInfo.TYPE_BUILTIN_SPEAKER }
        val routed = chosen?.let(audio::setCommunicationDevice) == true
        worn = if (routed) headset else null
        return headset == null || routed
    }

    private val devices = object : AudioDeviceCallback() {
        override fun onAudioDevicesAdded(added: Array<out AudioDeviceInfo>) {
            if (running && worn == null && added.any { it.type in WORN }) route()
        }

        override fun onAudioDevicesRemoved(removed: Array<out AudioDeviceInfo>) {
            val device = worn ?: return
            if (running && removed.any { it.id == device.id }) lost()
        }
    }

    private fun hear(record: AudioRecord) {
        val sound = ShortArray(HEARD_SAMPLES)
        val samples = FloatArray(HEARD_SAMPLES)
        while (running) {
            val count = record.read(sound, 0, sound.size)
            if (!running) return
            check(count >= 0) { "The microphone stopped with $count." }
            var power = 0f
            for (index in 0 until count) {
                samples[index] = sound[index] / FULL_SCALE
                power += samples[index] * samples[index]
            }
            if (count == 0) continue
            runtime.talkHear(samples, count)
            heard(sound, count)
            val decibels = 20 * log10(maxOf(sqrt(power / count), QUIETEST))
            level = ((decibels + 50f) / 45f).coerceIn(0f, 1f)
        }
    }

    // AudioTrack.stop() drains a stream. Interruptions and hangups must discard the queued voice.
    private fun discardAudio(track: AudioTrack) {
        synchronized(track) {
            track.pause()
            track.flush()
            if (running) track.play()
        }
    }

    private fun play(track: AudioTrack) {
        val stamp = AudioTimestamp()
        var sound: FloatArray? = null
        var written = 0
        while (running) {
            if (sound == null) playback.awaitWork()
            if (!running) return
            if (playback.takeHush()) {
                discardAudio(track)
                sound = null
            }
            if (sound == null) {
                sound = playback.next()
                written = 0
            }
            var wrote = 0
            sound?.let { samples ->
                wrote = track.write(samples, written, samples.size - written, AudioTrack.WRITE_NON_BLOCKING)
                check(wrote >= 0) { "The loudspeaker stopped with $wrote." }
                written += wrote
                if (written == samples.size) sound = null
            }
            for (sounded in playback.played(played(track, stamp))) {
                runtime.talkSounded(sounded.sentence, sounded.ended)
            }
            if (wrote == 0) Thread.sleep(PLAYING_MILLIS)
        }
    }

    // The system's count of played samples is exact only while fresh, and its count of taken samples is
    // ahead of the ear.
    private fun played(track: AudioTrack, stamp: AudioTimestamp): Long {
        val taken = track.playbackHeadPosition.toLong() and 0xFFFFFFFFL
        if (!track.getTimestamp(stamp)) return taken
        val age = System.nanoTime() - stamp.nanoTime
        if (age !in 0..FRESH_NANOS || stamp.framePosition > taken) return taken
        return minOf(taken, stamp.framePosition + age * Ffi.TALK_VOICE_RATE / NANOS_IN_SECOND)
    }

    internal companion object {
        @Volatile
        private var lastStop: CompletableDeferred<Unit>? = null

        suspend fun awaitPreviousStop() {
            lastStop?.await()
        }

        const val FULL_SCALE = 32_768f
        const val QUIETEST = 0.000_01f
        val WORN = setOf(
            AudioDeviceInfo.TYPE_BLUETOOTH_SCO,
            AudioDeviceInfo.TYPE_BLE_HEADSET,
            AudioDeviceInfo.TYPE_HEARING_AID,
            AudioDeviceInfo.TYPE_WIRED_HEADSET,
            AudioDeviceInfo.TYPE_WIRED_HEADPHONES,
            AudioDeviceInfo.TYPE_USB_HEADSET
        )
    }
}
