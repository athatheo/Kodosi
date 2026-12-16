package com.kodosi.mobile.chat

import android.app.LocaleManager
import android.content.Context
import android.content.Intent
import android.media.AudioFormat
import android.os.Bundle
import android.os.ParcelFileDescriptor
import android.os.SystemClock
import android.speech.ModelDownloadListener
import android.speech.RecognitionListener
import android.speech.RecognitionSupport
import android.speech.RecognitionSupportCallback
import android.speech.RecognizerIntent
import android.speech.SpeechRecognizer
import android.util.Log
import java.util.Locale

private const val MODEL_CHECK_MILLIS = 2_000L

private const val SESSION_MILLIS = 300_000

private const val RETRY_MILLIS = 250L
private const val RETRIES = 3

private const val TAG = "Kodosi"
private const val UNSTABLE_TEXT = "android.speech.extra.UNSTABLE_TEXT"

internal enum class TalkNote { MICROPHONE, UNAVAILABLE, FAILED }

internal fun Float.fullScaleDecibels(): Double = -60.0 + (this + 2.0) * 40.0 / 12.0

internal class SpeechHearing(
    private val context: Context,
    private val hears: Hears,
    private val sourceRate: Int = 0,
    private val source: (() -> ParcelFileDescriptor)? = null
) {
    interface Hears {
        fun listening(listens: Boolean)

        fun began() = Unit

        fun level(rmsdB: Float)

        fun quiet()

        fun partial(words: String)

        fun segment(words: String)

        fun sessionEnded(words: String?)

        fun stopped(note: TalkNote?)
    }

    var hints: List<String> = emptyList()

    private var recognizer: SpeechRecognizer? = null
    private var language = ""
    private var ready = false

    private var listens = false

    private var heard = false

    private var fetched = false

    private var segmented = false

    private var retryAt: Long? = null
    private var retries = 0

    private var modelCheckedAt: Long? = null

    private fun languages(): List<Locale> {
        val locales = context.getSystemService(LocaleManager::class.java).systemLocales
        return (0 until locales.size()).map { locales[it].stripExtensions() }
            .ifEmpty { listOf(Locale.getDefault().stripExtensions()) }
    }

    fun start(wanted: List<Locale> = languages()) {
        val starting = newRecognizer()
        listens = false
        heard = false
        fetched = false
        language = wanted.first().toLanguageTag()
        starting.checkRecognitionSupport(
            intent(null),
            context.mainExecutor,
            object : RecognitionSupportCallback {
                override fun onSupportResult(support: RecognitionSupport) {
                    if (recognizer === starting) prepare(wanted, support)
                }

                override fun onError(error: Int) {
                    if (recognizer === starting) listen()
                }
            }
        )
    }

    fun stop() {
        recognizer?.destroy()
        recognizer = null
        modelCheckedAt = null
        retryAt = null
        retries = 0
        listens = false
    }

    fun tick(now: Long) {
        val checked = modelCheckedAt
        if (checked != null && now - checked >= MODEL_CHECK_MILLIS) checkModel(now)
        val retry = retryAt
        if (retry != null && now >= retry) restart()
    }

    fun flush() {
        if (ready) recognizer?.stopListening()
    }

    fun restart() {
        if (recognizer == null) return
        retryAt = null
        newRecognizer()
        listen()
    }

    private fun prepare(wanted: List<Locale>, support: RecognitionSupport) {
        val downloadable = support.pendingOnDeviceLanguages + support.supportedOnDeviceLanguages
        for (locale in wanted) {
            closestLanguage(locale, support.installedOnDeviceLanguages)?.let {
                language = it
                listen()
                return
            }
            closestLanguage(locale, downloadable)?.let {
                language = it
                download()
                return
            }
        }
        val told = support.installedOnDeviceLanguages.isNotEmpty() || downloadable.isNotEmpty()
        if (told) halt(SpeechRecognizer.ERROR_LANGUAGE_NOT_SUPPORTED) else listen()
    }

    private fun download() {
        val downloading = recognizer ?: return
        modelCheckedAt = SystemClock.uptimeMillis()
        downloading.triggerModelDownload(
            intent(null),
            context.mainExecutor,
            object : ModelDownloadListener {
                override fun onProgress(completedPercent: Int) = Unit

                override fun onScheduled() = Unit

                override fun onSuccess() {
                    if (recognizer === downloading && modelCheckedAt != null) listen()
                }

                override fun onError(error: Int) {
                    if (recognizer !== downloading || modelCheckedAt == null) return
                    if (error == SpeechRecognizer.ERROR_CANNOT_LISTEN_TO_DOWNLOAD_EVENTS) {
                        downloading.triggerModelDownload(intent(null))
                    } else {
                        halt(error)
                    }
                }
            }
        )
    }

    private fun checkModel(now: Long) {
        val checking = recognizer ?: return
        modelCheckedAt = now
        checking.checkRecognitionSupport(
            intent(null),
            context.mainExecutor,
            object : RecognitionSupportCallback {
                override fun onSupportResult(support: RecognitionSupport) {
                    val installed = support.installedOnDeviceLanguages.any { it.equals(language, ignoreCase = true) }
                    if (recognizer === checking && modelCheckedAt != null && installed) listen()
                }

                override fun onError(error: Int) = Unit
            }
        )
    }

    private fun listen() {
        val listener = recognizer ?: return
        modelCheckedAt = null
        ready = false
        segmented = false
        listener.startListening(intent(source?.invoke()))
    }

    private fun intent(sound: ParcelFileDescriptor?): Intent = Intent(RecognizerIntent.ACTION_RECOGNIZE_SPEECH)
        .putExtra(RecognizerIntent.EXTRA_LANGUAGE_MODEL, RecognizerIntent.LANGUAGE_MODEL_FREE_FORM)
        .putExtra(RecognizerIntent.EXTRA_LANGUAGE, language)
        .putExtra(RecognizerIntent.EXTRA_PARTIAL_RESULTS, true)
        .putExtra(RecognizerIntent.EXTRA_ENABLE_FORMATTING, RecognizerIntent.FORMATTING_OPTIMIZE_QUALITY)
        .putExtra(RecognizerIntent.EXTRA_HIDE_PARTIAL_TRAILING_PUNCTUATION, true)
        .putExtra(RecognizerIntent.EXTRA_MASK_OFFENSIVE_WORDS, false)
        .putStringArrayListExtra(RecognizerIntent.EXTRA_BIASING_STRINGS, ArrayList(hints))
        .putExtra(RecognizerIntent.EXTRA_SEGMENTED_SESSION, RecognizerIntent.EXTRA_SPEECH_INPUT_MINIMUM_LENGTH_MILLIS)
        .putExtra(RecognizerIntent.EXTRA_SPEECH_INPUT_MINIMUM_LENGTH_MILLIS, SESSION_MILLIS)
        .apply {
            if (sound != null) {
                putExtra(RecognizerIntent.EXTRA_AUDIO_SOURCE, sound)
                putExtra(RecognizerIntent.EXTRA_AUDIO_SOURCE_CHANNEL_COUNT, 1)
                putExtra(RecognizerIntent.EXTRA_AUDIO_SOURCE_ENCODING, AudioFormat.ENCODING_PCM_16BIT)
                putExtra(RecognizerIntent.EXTRA_AUDIO_SOURCE_SAMPLING_RATE, sourceRate)
            }
        }

    private fun newRecognizer(): SpeechRecognizer {
        recognizer?.destroy()
        return SpeechRecognizer.createOnDeviceSpeechRecognizer(context).also {
            it.setRecognitionListener(Session(it))
            recognizer = it
        }
    }

    private fun failed(error: Int) {
        val silent = error == SpeechRecognizer.ERROR_NO_MATCH || error == SpeechRecognizer.ERROR_SPEECH_TIMEOUT
        val refused = error == SpeechRecognizer.ERROR_RECOGNIZER_BUSY || error == SpeechRecognizer.ERROR_CLIENT ||
            error == SpeechRecognizer.ERROR_SERVER_DISCONNECTED
        when {
            silent && ready -> {
                hears.sessionEnded(null)
                listen()
            }

            refused && listens && retries < RETRIES -> {
                retries++
                retryAt = SystemClock.uptimeMillis() + RETRY_MILLIS
                hears.sessionEnded(null)
            }

            error == SpeechRecognizer.ERROR_LANGUAGE_UNAVAILABLE && !heard && !fetched -> {
                fetched = true
                listens = false
                hears.listening(false)
                download()
            }

            else -> halt(error)
        }
    }

    private fun halt(error: Int) {
        Log.w(TAG, "Talk mode stopped on speech recognition error $error.")
        val note = when {
            heard -> null

            error == SpeechRecognizer.ERROR_INSUFFICIENT_PERMISSIONS -> TalkNote.MICROPHONE

            error == SpeechRecognizer.ERROR_LANGUAGE_NOT_SUPPORTED ||
                error == SpeechRecognizer.ERROR_LANGUAGE_UNAVAILABLE -> TalkNote.UNAVAILABLE

            else -> TalkNote.FAILED
        }
        stop()
        hears.stopped(note)
    }

    private fun wordsCame(words: String) {
        if (words.isBlank()) return
        heard = true
        retries = 0
    }

    private inner class Session(private val hearer: SpeechRecognizer) : RecognitionListener {
        private val current: Boolean get() = hearer === recognizer

        override fun onReadyForSpeech(params: Bundle?) {
            if (!current) return
            ready = true
            if (listens) return
            listens = true
            hears.listening(true)
        }

        override fun onRmsChanged(rmsdB: Float) {
            if (current && listens) hears.level(rmsdB)
        }

        override fun onPartialResults(partialResults: Bundle?) {
            if (!current) return
            val words = partialResults.partialWords()
            wordsCame(words)
            hears.partial(words)
        }

        override fun onSegmentResults(segmentResults: Bundle) {
            if (!current) return
            segmented = true
            val words = segmentResults.finalWords()
            wordsCame(words)
            hears.segment(words)
        }

        override fun onResults(results: Bundle?) {
            if (!current) return
            val words = results.finalWords()
            wordsCame(words)
            // After segment results, the final results repeat the speech of the whole session.
            hears.sessionEnded(words.takeUnless { segmented })
            listen()
        }

        override fun onEndOfSegmentedSession() {
            if (!current) return
            hears.sessionEnded(null)
            listen()
        }

        override fun onError(error: Int) {
            if (current) failed(error)
        }

        override fun onBeginningOfSpeech() {
            if (current && listens) hears.began()
        }

        override fun onBufferReceived(buffer: ByteArray?) = Unit

        override fun onEndOfSpeech() {
            if (current) hears.quiet()
        }

        override fun onEvent(eventType: Int, params: Bundle?) = Unit
    }
}

private fun Bundle?.partialWords(): String = joinedWords(
    this?.getStringArrayList(SpeechRecognizer.RESULTS_RECOGNITION)?.firstOrNull().orEmpty().trim(),
    this?.getStringArrayList(UNSTABLE_TEXT)?.firstOrNull().orEmpty().trim()
)

private fun Bundle?.finalWords(): String =
    this?.getStringArrayList(SpeechRecognizer.RESULTS_RECOGNITION)?.firstOrNull().orEmpty()

private fun closestLanguage(wanted: Locale, offered: List<String>): String? {
    val spoken = offered.filter { Locale.forLanguageTag(it).spokenLanguage == wanted.spokenLanguage }
    return spoken.firstOrNull { it.equals(wanted.toLanguageTag(), ignoreCase = true) }
        ?: spoken.firstOrNull { Locale.forLanguageTag(it).country == wanted.country }
        ?: spoken.firstOrNull()
}

private val Locale.spokenLanguage: String get() = if (language == "cmn") "zh" else language
