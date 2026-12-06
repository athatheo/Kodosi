package com.kodosi.mobile.dosi

import android.content.Context
import android.content.Intent
import android.net.Uri
import com.kodosi.mobile.SentFiles
import com.kodosi.mobile.chat.ChatAttachments
import kotlinx.coroutines.CompletableDeferred

internal class DosiShare(val account: String, val text: String, val streams: List<Uri>) {
    val released = CompletableDeferred<Unit>()

    class TextTooLong : IllegalArgumentException()

    fun fitsAfter(draft: CharSequence): Boolean {
        if (text.isEmpty()) return true
        if (draft.length > MAX_TEXT_BYTES) return false
        val before = if (draft.isEmpty()) 0 else draft.toString().encodeToByteArray().size + 1
        return before + text.encodeToByteArray().size <= MAX_TEXT_BYTES
    }

    companion object {
        private const val MAX_TEXT_BYTES = 24 * 1024

        fun read(context: Context, intent: Intent, account: String, grantedByCaller: (Uri) -> Boolean): DosiShare {
            val mostFiles = ChatAttachments.MOST
            val streams = linkedSetOf<Uri>()
            val words = linkedSetOf<String>()
            var bytes = 0
            fun addText(text: CharSequence?) {
                if (text == null) return
                if (text.length > MAX_TEXT_BYTES) throw TextTooLong()
                val value = text.toString().trim()
                if (value.isEmpty() || !words.add(value)) return
                bytes += value.encodeToByteArray().size + if (words.size > 1) 1 else 0
                if (bytes > MAX_TEXT_BYTES) throw TextTooLong()
            }
            fun addUri(uri: Uri) {
                // A grant from another caller already held by this process does not authorize this share.
                require((intent.flags and Intent.FLAG_GRANT_READ_URI_PERMISSION) != 0)
                require(SentFiles.hasReadGrant(context, uri) && grantedByCaller(uri))
                streams += uri
                require(streams.size <= mostFiles)
            }
            when (intent.action) {
                Intent.ACTION_SEND -> {
                    if (intent.hasExtra(Intent.EXTRA_STREAM)) {
                        val file = intent.getParcelableExtra(Intent.EXTRA_STREAM, Uri::class.java)
                        addUri(requireNotNull(file))
                    }
                    addText(intent.getCharSequenceExtra(Intent.EXTRA_TEXT))
                }

                Intent.ACTION_SEND_MULTIPLE -> {
                    if (intent.hasExtra(Intent.EXTRA_STREAM)) {
                        val files =
                            requireNotNull(intent.getParcelableArrayListExtra(Intent.EXTRA_STREAM, Uri::class.java))
                        require(files.size <= mostFiles)
                        files.forEach(::addUri)
                    }
                    val captions = intent.getCharSequenceArrayListExtra(Intent.EXTRA_TEXT)
                    if (captions != null) {
                        require(captions.size <= mostFiles)
                        captions.forEach(::addText)
                    } else {
                        addText(intent.getCharSequenceExtra(Intent.EXTRA_TEXT))
                    }
                }

                else -> throw IllegalArgumentException()
            }
            fun addLinkOrStream(uri: Uri) {
                if (uri.scheme == "https" || uri.scheme == "http") addText(uri.toString()) else addUri(uri)
            }
            intent.clipData?.let { clip ->
                require(clip.itemCount <= mostFiles + 1)
                for (i in 0 until clip.itemCount) {
                    val item = clip.getItemAt(i)
                    addText(item.text)
                    item.uri?.let(::addLinkOrStream)
                }
            }
            intent.data?.let(::addLinkOrStream)
            if (words.isEmpty()) addText(intent.getCharSequenceExtra(Intent.EXTRA_SUBJECT))
            require(words.isNotEmpty() || streams.isNotEmpty())
            return DosiShare(account, words.joinToString("\n"), streams.toList())
        }
    }
}
