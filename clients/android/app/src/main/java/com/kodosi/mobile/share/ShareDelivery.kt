package com.kodosi.mobile.share

import android.content.Context
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.chat.ChatAttachments
import com.kodosi.mobile.chat.DraftAttachment
import com.kodosi.mobile.chat.DraftFile
import com.kodosi.mobile.chat.DraftPicture
import com.kodosi.mobile.dosi.canvas
import com.kodosi.mobile.dosi.computer
import com.kodosi.mobile.dosi.computers
import com.kodosi.mobile.runtime.RuntimeFailure
import com.kodosi.mobile.runtime.fields
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext

internal suspend fun deliverShare(
    model: AppModel,
    context: Context,
    share: IncomingShare,
    destination: ShareDestination,
    note: String,
    side: Int,
    openDosi: () -> Unit,
    openSession: (String) -> Unit
): String? {
    val text = try {
        share.combine(note)
    } catch (_: IncomingShare.TextTooLong) {
        return context.getString(R.string.share_text_too_long)
    }
    val staged = mutableListOf<DraftAttachment>()
    try {
        val most = ChatAttachments.MOST
        val limit = context.resources.getQuantityString(
            R.plurals.chat_files_too_many,
            most,
            most,
            ChatAttachments.MOST_BYTES shr 20
        )
        for (uri in share.streams) {
            val next = ChatAttachments.ready(context, uri, side, limit)
            if (staged.size >= most || !ChatAttachments.fits(staged, next)) {
                withContext(NonCancellable) { next.discard() }
                throw RuntimeFailure(limit)
            }
            staged += next
        }
    } catch (failure: RuntimeFailure) {
        withContext(NonCancellable) { staged.forEach { it.discard() } }
        return failure.message ?: context.getString(R.string.share_unreadable)
    }
    model.consumeShare(share)
    when (destination) {
        is ShareDestination.Dosi -> deliverToDosi(model, context, destination.device, text, staged, openDosi)
        is ShareDestination.Session -> deliverToSession(model, context, destination.id, text, staged, openSession)
    }
    return null
}

private suspend fun deliverToDosi(
    model: AppModel,
    context: Context,
    device: String?,
    text: String,
    staged: List<DraftAttachment>,
    openDosi: () -> Unit
) {
    if (device != null) model.dosi.pick(device)
    openDosi()
    val ready = waitUntil(10_000L) {
        val account = model.account.state.value
        val dosi = model.dosi.state.value
        val target = device?.let { id -> dosi.computers(account).firstOrNull { it.device == id } }
            ?: dosi.computer(account)
        account.isReady && dosi.connected && target != null
    }
    val account = model.account.state.value
    val dosi = model.dosi.state.value
    val computer = device?.let { id -> dosi.computers(account).firstOrNull { it.device == id } }
        ?: dosi.computer(account)
    if (!ready || computer == null) {
        val message = context.getString(R.string.no_computer)
        model.dosi.draft.restore(text, staged, message)
        model.notify(message)
        return
    }
    model.dosi.pick(computer.device)
    if (staged.isNotEmpty()) {
        val connected = connectDosiCanvas(model, computer.device)
        if (!connected) {
            val message = "${computer.name} · ${context.getString(R.string.not_connected)}"
            model.dosi.draft.restore(text, staged, message)
            model.notify(message)
            return
        }
    }
    try {
        model.dosi.send(text, computer, staged)
        withContext(NonCancellable) { staged.forEach { it.discard() } }
    } catch (failure: RuntimeFailure) {
        val message = failure.message ?: model.words.didNotWork
        model.dosi.draft.restore(text, staged, message)
        model.notify(message)
    }
}

private suspend fun connectDosiCanvas(model: AppModel, device: String): Boolean {
    fun currentCanvas() = model.dosi.state.value.canvases.firstOrNull {
        it.hostDeviceId == device && it.isOwner && it.ownerUserId == model.account.state.value.userId
    }
    if (currentCanvas() == null) {
        waitUntil(5_000L) { currentCanvas() != null }
    }
    val canvas = currentCanvas() ?: return false
    if (canvas.isConnected) return true
    if (!canvas.canOpen) return false
    model.sessions.open(canvas.id)
    return waitUntil(8_000L) { currentCanvas()?.isConnected == true }
}

private suspend fun deliverToSession(
    model: AppModel,
    context: Context,
    sessionId: String,
    text: String,
    staged: List<DraftAttachment>,
    openSession: (String) -> Unit
) {
    if (!model.sessions.state.value.loaded) {
        model.sessions.list()
    }
    waitUntil(10_000L) {
        model.sessions.notificationTarget(sessionId) != null || model.sessions.session(sessionId) != null
    }
    val initial = model.sessions.notificationTarget(sessionId) ?: model.sessions.session(sessionId)
    if (initial == null) {
        withContext(NonCancellable) { staged.forEach { it.discard() } }
        model.notify(context.getString(R.string.share_session_unavailable))
        return
    }
    var session = initial
    openSession(session.id)
    if (!session.isConnected && session.canOpen) {
        val id = session.id
        model.sessions.open(id)
        waitUntil(8_000L) { model.sessions.session(id)?.isConnected == true }
        session = model.sessions.session(id) ?: session
    }
    if (session.face != null && session.agent.isAgent) {
        val chat = model.canvas.chat(session.id)
        val pictures = staged.filterIsInstance<DraftPicture>().map { it.file }
        val files = staged.filterIsInstance<DraftFile>().map { it.file }
        try {
            chat.sendDirect(text, pictures = pictures, files = files)
            withContext(NonCancellable) { staged.forEach { it.discard() } }
        } catch (failure: RuntimeFailure) {
            if (text.isNotEmpty()) chat.write(text)
            chat.attachments.adopt(staged)
            model.notify(failure.message?.takeIf { it.isNotBlank() } ?: model.words.didNotWork)
        }
        return
    }
    if (!session.canControl) {
        withContext(NonCancellable) { staged.forEach { it.discard() } }
        model.notify(context.getString(R.string.not_connected))
        return
    }
    try {
        val pictures = staged.filterIsInstance<DraftPicture>()
        val files = staged.filterIsInstance<DraftFile>()
        if (files.isEmpty() && pictures.size == 1) {
            model.sessions.act("session.picture", session, fields("path" to pictures[0].file.absolutePath))
        } else if (staged.isNotEmpty()) {
            model.sessions.act("session.files", session, fields("paths" to staged.map { it.file.absolutePath }))
        }
        val trimmed = text.trim()
        if (trimmed.isNotEmpty()) {
            model.sessions.act(
                "session.input",
                session,
                fields("text" to if (staged.isNotEmpty()) " $trimmed" else trimmed, "enter" to false)
            )
        }
    } catch (failure: RuntimeFailure) {
        model.notify(failure.message ?: model.words.didNotWork)
    } finally {
        withContext(NonCancellable) { staged.forEach { it.discard() } }
    }
}

private suspend fun waitUntil(timeoutMs: Long, condition: () -> Boolean): Boolean {
    val deadline = System.nanoTime() + timeoutMs * 1_000_000L
    while (true) {
        if (condition()) return true
        if (System.nanoTime() >= deadline) return false
        delay(50L)
    }
}
