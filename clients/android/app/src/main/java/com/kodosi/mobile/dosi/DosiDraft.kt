package com.kodosi.mobile.dosi

import android.content.Context
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.clearText
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import com.kodosi.mobile.R
import com.kodosi.mobile.chat.DraftAttachment
import com.kodosi.mobile.chat.DraftAttachments
import com.kodosi.mobile.runtime.RuntimeFailure
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch

internal class DosiDraft(private val parent: CoroutineScope) {
    val scope = CoroutineScope(parent.coroutineContext + SupervisorJob(parent.coroutineContext[Job]))
    val words = TextFieldState()
    var sending by mutableStateOf(false)
        private set
    var failure by mutableStateOf<String?>(null)
        private set
    val attachments = DraftAttachments({ sending }) { failure = null }
    val occupied: Boolean get() = words.text.isNotEmpty() || attachments.items.isNotEmpty() || attachments.preparing > 0

    fun addShare(context: Context, share: DosiShare, side: Int): Job =
        scope.launch(start = CoroutineStart.UNDISPATCHED) {
            attachments.add(context, share.streams, side) {
                if (!share.fitsAfter(
                        words.text
                    )
                ) {
                    throw RuntimeFailure(context.getString(R.string.dosi_share_text_too_long))
                }
                if (share.text.isNotEmpty()) {
                    words.edit {
                        if (length > 0) append("\n")
                        append(share.text)
                    }
                }
            }
        }

    fun submit(send: suspend (String, List<DraftAttachment>) -> Unit) {
        val text = words.text.toString()
        val sent = attachments.items
        if (sending || attachments.preparing > 0 || (text.isBlank() && sent.isEmpty())) return
        sending = true
        failure = null
        attachments.refusal = null
        scope.launch(start = CoroutineStart.UNDISPATCHED) {
            try {
                send(text, sent)
                if (words.text.toString() == text) words.clearText()
                attachments.discard(sent)
            } catch (error: RuntimeFailure) {
                failure = error.localizedMessage
            } finally {
                sending = false
            }
        }
    }

    fun close() {
        scope.cancel()
        words.clearText()
        parent.launch(start = CoroutineStart.UNDISPATCHED) { attachments.discard(attachments.items) }
    }
}
