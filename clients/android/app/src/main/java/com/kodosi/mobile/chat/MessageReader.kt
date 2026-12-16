package com.kodosi.mobile.chat

import android.content.Context
import android.media.AudioManager
import android.os.Handler
import android.os.Looper
import android.speech.tts.TextToSpeech
import android.speech.tts.UtteranceProgressListener
import android.view.textclassifier.TextClassificationManager
import android.view.textclassifier.TextLanguage
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import java.util.Locale
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

internal object MessageReader {
    var reading by mutableStateOf<String?>(null)
        private set
    private val main = Handler(Looper.getMainLooper())
    private var voice: TextToSpeech? = null
    private var ready = CompletableDeferred<Boolean>()
    private var said = 0
    private var soniox: SonioxReader? = null

    suspend fun read(context: Context, text: String) {
        stop()
        val id = said
        val speech = context.speechAccount
        val revision = speech.active
        val (words, language) = withContext(Dispatchers.Default) {
            val spoken = spoken(text)
            spoken to language(context, spoken)
        }
        if (id != said || words.isEmpty()) return
        if (revision != null) {
            if (speech.active != revision) return
            reading = text
            val player = SonioxReader(speech, revision, context.getSystemService(AudioManager::class.java)) {
                if (id == said) stop()
            }
            soniox = player
            player.read(words, (language ?: Locale.getDefault()).toLanguageTag())
            return
        }
        val voice = voice(context)
        if (!ready.await()) {
            voice.shutdown()
            this.voice = null
            ready = CompletableDeferred()
            return
        }
        if (id != said) return
        voice.language = language?.takeIf { voice.isLanguageAvailable(it) >= TextToSpeech.LANG_AVAILABLE }
            ?: Locale.getDefault()
        val limit = TextToSpeech.getMaxSpeechInputLength().coerceAtLeast(1000)
        val chunks = split(words, limit)
        if (chunks.isEmpty()) return
        reading = text
        for ((index, chunk) in chunks.withIndex()) {
            val mode = if (index == 0) TextToSpeech.QUEUE_FLUSH else TextToSpeech.QUEUE_ADD
            val tag = if (index == chunks.lastIndex) id.toString() else "$id:$index"
            if (voice.speak(chunk, mode, null, tag) == TextToSpeech.ERROR) {
                if (id == said) reading = null
                voice.stop()
                return
            }
        }
    }

    private fun split(text: String, limit: Int): List<String> {
        if (text.length <= limit) return listOf(text)
        val chunks = mutableListOf<String>()
        var start = 0
        while (start < text.length) {
            val maxEnd = (start + limit).coerceAtMost(text.length)
            var end = maxEnd
            if (end < text.length) {
                val para = text.lastIndexOf("\n\n", end - 1).takeIf { it > start + limit / 2 }
                val line = text.lastIndexOf('\n', end - 1).takeIf { it > start + limit / 2 }
                val space = text.lastIndexOf(' ', end - 1).takeIf { it > start + limit / 2 }
                end = para ?: line ?: space ?: maxEnd
            }
            val piece = text.substring(start, end).trim()
            if (piece.isNotEmpty()) chunks += piece
            start = if (end > start) end else maxEnd
        }
        return chunks
    }

    fun stop() {
        said += 1
        reading = null
        soniox?.stop()
        soniox = null
        voice?.stop()
    }

    fun stopCloud() {
        if (soniox != null) stop()
    }

    private fun voice(context: Context): TextToSpeech = voice ?: TextToSpeech(context.applicationContext) { status ->
        ready.complete(status == TextToSpeech.SUCCESS)
    }.also { created ->
        created.setOnUtteranceProgressListener(object : UtteranceProgressListener() {
            override fun onStart(utteranceId: String?) = Unit

            override fun onDone(utteranceId: String?) = ended(utteranceId)

            override fun onStop(utteranceId: String?, interrupted: Boolean) = stopped(utteranceId)

            override fun onError(utteranceId: String?, errorCode: Int) = failed(utteranceId)

            @Deprecated("Deprecated in Java")
            override fun onError(utteranceId: String?) = failed(utteranceId)
        })
        voice = created
    }

    private fun ended(utteranceId: String?) {
        main.post {
            if (utteranceId == said.toString()) reading = null
        }
    }

    private fun stopped(utteranceId: String?) {
        main.post {
            val current = said.toString()
            if (utteranceId == current || utteranceId?.startsWith("$current:") == true) reading = null
        }
    }

    private fun failed(utteranceId: String?) {
        main.post {
            val current = said.toString()
            if (utteranceId == current || utteranceId?.startsWith("$current:") == true) {
                reading = null
                voice?.stop()
            }
        }
    }

    private fun language(context: Context, words: String): Locale? {
        val classifier = context.getSystemService(TextClassificationManager::class.java)?.textClassifier ?: return null
        val found = classifier.detectLanguage(TextLanguage.Request.Builder(words.take(MOST_DETECTED)).build())
        if (found.localeHypothesisCount == 0) return null
        val likeliest = found.getLocale(0)
        return likeliest.toLocale().takeIf { found.getConfidenceScore(likeliest) >= SURE }
    }

    private fun spoken(text: String): String = ProseBlock.of(text, null).map { block ->
        when (block.kind) {
            ProseBlock.Kind.TEXT, ProseBlock.Kind.HEADING -> block.runs.plain

            ProseBlock.Kind.CODE -> block.text

            ProseBlock.Kind.TABLE -> (listOf(block.header) + block.rows).filter { it.isNotEmpty() }
                .joinToString("\n") { row -> row.joinToString(", ") { it.plain } }

            ProseBlock.Kind.RULE -> ""
        }
    }.filter { it.isNotEmpty() }.joinToString("\n\n")

    private const val MOST_DETECTED = 2000
    private const val SURE = 0.5f
}
