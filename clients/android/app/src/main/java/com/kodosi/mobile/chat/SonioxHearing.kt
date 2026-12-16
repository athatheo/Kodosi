package com.kodosi.mobile.chat

import android.annotation.SuppressLint
import android.media.AudioFormat
import android.media.AudioRecord
import android.media.MediaRecorder
import android.util.Base64
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.runtime.flag
import com.kodosi.mobile.runtime.string
import java.nio.ByteBuffer
import java.nio.ByteOrder
import kotlin.math.log10
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext

internal class SonioxHearing(
    private val speech: SpeechAccount,
    revision: Long,
    private val hears: SpeechHearing.Hears
) {
    private var recording: Job? = null
    private var stopped = false
    private val stream = speech.Stream(
        revision,
        frame = { frame ->
            val text = frame.string("text").orEmpty()
            if (frame.flag("settled")) {
                if (text.codePoints().anyMatch(Character::isLetterOrDigit)) hears.segment(text)
            } else {
                hears.partial(text)
            }
        },
        ended = { problem ->
            if (!stopped) {
                problem?.let(speech.report)
                hears.stopped(null)
            }
        }
    )

    fun start() {
        stream.open(fields("kind" to "dictation", "languages" to SpeechAccount.languages())) {
            if (!stopped) record()
        }
    }

    fun flush() {
        if (!stream.send(fields("kind" to "flush"))) hears.stopped(TalkNote.FAILED)
    }

    fun stop() {
        stopped = true
        recording?.cancel()
        stream.cancel()
    }

    private fun record() {
        recording = speech.scope.launch {
            try {
                microphone.withLock { capture() }
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (_: Exception) {
                if (!stopped) hears.stopped(TalkNote.FAILED)
            }
        }
    }

    @SuppressLint("MissingPermission")
    private suspend fun capture() = withContext(Dispatchers.IO) {
        val format = AudioFormat.Builder()
            .setEncoding(AudioFormat.ENCODING_PCM_16BIT)
            .setSampleRate(16000)
            .setChannelMask(AudioFormat.CHANNEL_IN_MONO)
            .build()
        val mic = AudioRecord.Builder()
            .setAudioSource(MediaRecorder.AudioSource.VOICE_RECOGNITION)
            .setAudioFormat(format)
            .setBufferSizeInBytes(
                maxOf(AudioRecord.getMinBufferSize(16000, format.channelMask, format.encoding), 5120)
            )
            .build()
        try {
            mic.startRecording()
            check(mic.recordingState == AudioRecord.RECORDSTATE_RECORDING)
            withContext(Dispatchers.Main) { if (!stopped) hears.listening(true) }
            val data = ByteArray(640)
            val samples = ByteBuffer.wrap(data).order(ByteOrder.LITTLE_ENDIAN).asShortBuffer()
            var frames = 0
            while (isActive) {
                val count = mic.read(data, 0, data.size, AudioRecord.READ_NON_BLOCKING)
                check(count >= 0)
                if (count == 0) {
                    delay(10)
                    continue
                }
                check(
                    stream.send(
                        fields(
                            "kind" to "audio",
                            "data" to Base64.encodeToString(data, 0, count, Base64.NO_WRAP)
                        )
                    )
                )
                if (++frames % 3 == 0) {
                    var power = 0.0
                    for (i in 0 until count / 2) {
                        val sample = samples[i] / 32768.0
                        power += sample * sample
                    }
                    val db = 10.0 * log10((power * 2 / count).coerceAtLeast(1e-9))
                    withContext(Dispatchers.Main) {
                        if (!stopped) hears.level(((db + 60) * 12 / 40 - 2).toFloat())
                    }
                }
            }
        } finally {
            try {
                if (mic.recordingState == AudioRecord.RECORDSTATE_RECORDING) mic.stop()
            } finally {
                mic.release()
            }
        }
    }

    private companion object {
        val microphone = Mutex()
    }
}
