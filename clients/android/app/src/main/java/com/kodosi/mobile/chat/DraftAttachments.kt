package com.kodosi.mobile.chat

import android.content.Context
import android.net.Uri
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import com.kodosi.mobile.R
import com.kodosi.mobile.runtime.RuntimeFailure
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext

internal class DraftAttachments(private val sending: () -> Boolean, private val changed: () -> Unit = {}) {
    var items by mutableStateOf(emptyList<DraftAttachment>())
        private set
    var preparing by mutableIntStateOf(0)
        private set
    var refusal by mutableStateOf<String?>(null)

    private val readying = Mutex()

    suspend fun add(context: Context, uris: List<Uri>, side: Int, accepted: () -> Unit = {}) {
        if (sending()) return
        val most = ChatAttachments.MOST
        val limit = context.resources.getQuantityString(
            R.plurals.chat_files_too_many,
            most,
            most,
            ChatAttachments.MOST_BYTES shr 20
        )
        if (uris.size > most - items.size - preparing) {
            refusal = limit
            return
        }
        refusal = null
        preparing += uris.size
        val added = mutableListOf<DraftAttachment>()
        try {
            readying.withLock {
                for (uri in uris) {
                    val held = items + added
                    val next = ChatAttachments.ready(context, uri, side, limit)
                    added += next
                    currentCoroutineContext().ensureActive()
                    if (!ChatAttachments.fits(held, next)) throw RuntimeFailure(limit)
                }
                accepted()
                items = items + added
                added.clear()
                changed()
            }
        } catch (failure: RuntimeFailure) {
            refusal = failure.message
        } finally {
            preparing -= uris.size
            withContext(NonCancellable) { added.forEach { it.discard() } }
        }
    }

    suspend fun remove(item: DraftAttachment) {
        if (sending() || item !in items) return
        refusal = null
        discard(listOf(item))
    }

    suspend fun discard(sent: List<DraftAttachment>) {
        items = items - sent.toSet()
        changed()
        withContext(NonCancellable) { sent.forEach { it.discard() } }
    }

    fun add(picture: DraftPicture): Boolean {
        if (sending() || preparing > 0 || !ChatAttachments.fits(items, picture)) return false
        refusal = null
        items = items + picture
        changed()
        return true
    }

    fun adopt(added: List<DraftAttachment>) {
        if (added.isEmpty()) return
        val kept = mutableListOf<DraftAttachment>()
        val extra = mutableListOf<DraftAttachment>()
        for (item in added) {
            val held = items + kept
            if (held.size < ChatAttachments.MOST && ChatAttachments.fits(held, item)) {
                kept += item
            } else {
                extra += item
            }
        }
        if (kept.isNotEmpty()) {
            items = items + kept
            changed()
        }
        extra.forEach { it.file.delete() }
    }
}
