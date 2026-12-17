package com.kodosi.mobile.share

import android.content.Context
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.chat.ChatAttachments
import com.kodosi.mobile.chat.DraftAttachment
import com.kodosi.mobile.chat.DraftFile
import com.kodosi.mobile.chat.DraftPicture
import com.kodosi.mobile.dosi.DosiComputer
import com.kodosi.mobile.dosi.computer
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
    val epoch = model.commands.accountEpoch
    fun checkOwner() {
        if (model.commands.accountEpoch != epoch || model.incomingShare !== share ||
            model.account.state.value.userId != share.account
        ) {
            throw RuntimeFailure(model.words.accountChanged)
        }
    }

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
        checkOwner()
        when (destination) {
            is ShareDestination.Dosi -> deliverToDosi(
                model,
                context,
                destination.device,
                text,
                staged,
                openDosi,
                ::checkOwner
            )

            is ShareDestination.Session -> deliverToSession(
                model,
                context,
                destination.id,
                text,
                staged,
                openSession,
                ::checkOwner
            )
        }
        // Keep the sheet and its original URI grants until delivery or a complete draft transfer.
        model.consumeShare(share)
        return null
    } catch (failure: RuntimeFailure) {
        return failure.message ?: context.getString(R.string.share_unreadable)
    } finally {
        withContext(NonCancellable) { staged.forEach { it.discard() } }
    }
}

private suspend fun deliverToDosi(
    model: AppModel,
    context: Context,
    device: String?,
    text: String,
    staged: MutableList<DraftAttachment>,
    openDosi: () -> Unit,
    checkOwner: () -> Unit
) {
    fun target(): DosiComputer? = model.dosi.state.value.computer(model.account.state.value, device)

    val ready = waitUntil(10_000L) {
        checkOwner()
        model.account.state.value.isReady && model.dosi.state.value.connected && target() != null
    }
    val computer = target() ?: throw RuntimeFailure(
        context.getString(if (device == null) R.string.no_computer else R.string.share_choose_computer)
    )
    try {
        if (!ready || (staged.isNotEmpty() && !connectDosiCanvas(model, computer.device, checkOwner))) {
            throw RuntimeFailure("${computer.name} · ${context.getString(R.string.not_connected)}")
        }
        checkOwner()
        if (model.account.state.value.otherDevice(computer.device) == null) {
            throw RuntimeFailure(context.getString(R.string.share_choose_computer))
        }
        model.dosi.send(text, computer, staged)
    } catch (failure: RuntimeFailure) {
        checkOwner()
        if (model.account.state.value.otherDevice(computer.device) == null) throw failure
        val message = failure.message ?: model.words.didNotWork
        if (!model.dosi.draft.restore(text, staged, message)) {
            if (model.dosi.draft.sending || model.dosi.draft.attachments.preparing > 0) {
                throw RuntimeFailure(context.getString(R.string.try_again))
            }
            throw RuntimeFailure(context.getString(R.string.share_draft_full))
        }
        staged.clear()
        model.notify(message)
    }
    checkOwner()
    model.dosi.pick(computer.device)
    openDosi()
}

private suspend fun connectDosiCanvas(model: AppModel, device: String, checkOwner: () -> Unit): Boolean {
    val owner = model.account.state.value.userId
    fun currentCanvas() = model.dosi.state.value.canvases.firstOrNull {
        it.hostDeviceId == device && it.isOwner && it.ownerUserId == owner
    }
    if (currentCanvas() == null) {
        waitUntil(5_000L) {
            checkOwner()
            currentCanvas() != null
        }
    }
    checkOwner()
    val canvas = currentCanvas() ?: return false
    if (canvas.isConnected) return true
    if (!canvas.canOpen) return false
    model.sessions.open(canvas.id)
    return waitUntil(8_000L) {
        checkOwner()
        currentCanvas()?.isConnected == true
    }
}

private suspend fun deliverToSession(
    model: AppModel,
    context: Context,
    sessionId: String,
    text: String,
    staged: MutableList<DraftAttachment>,
    openSession: (String) -> Unit,
    checkOwner: () -> Unit
) {
    if (!model.sessions.state.value.loaded) {
        model.sessions.list()
    }
    waitUntil(10_000L) {
        checkOwner()
        model.sessions.notificationTarget(sessionId) != null || model.sessions.session(sessionId) != null
    }
    val initial = model.sessions.notificationTarget(sessionId) ?: model.sessions.session(sessionId)
        ?: throw RuntimeFailure(context.getString(R.string.share_session_unavailable))
    var session = initial
    if (!session.shareable) throw RuntimeFailure(context.getString(R.string.share_session_unavailable))
    if (!session.isConnected && session.canOpen) {
        val id = session.id
        model.sessions.open(id)
        waitUntil(8_000L) {
            checkOwner()
            model.sessions.session(id)?.isConnected == true
        }
        session =
            model.sessions.session(id) ?: throw RuntimeFailure(context.getString(R.string.share_session_unavailable))
    }
    checkOwner()
    if (!session.shareable) throw RuntimeFailure(context.getString(R.string.share_session_unavailable))
    if (session.face != null && session.agent.isAgent) {
        val chat = model.canvas.chat(session.id)
        val pictures = staged.filterIsInstance<DraftPicture>().map { it.file }
        val files = staged.filterIsInstance<DraftFile>().map { it.file }
        try {
            chat.sendDirect(text, pictures = pictures, files = files)
        } catch (failure: RuntimeFailure) {
            checkOwner()
            if (!chat.attachments.adopt(staged)) {
                val busy = chat.sending.value || chat.attachments.preparing > 0
                throw RuntimeFailure(context.getString(if (busy) R.string.try_again else R.string.share_draft_full))
            }
            staged.clear()
            if (text.isNotEmpty()) chat.write(text)
            model.notify(failure.message?.takeIf { it.isNotBlank() } ?: model.words.didNotWork)
        }
    } else {
        if (!session.canControl) throw RuntimeFailure(context.getString(R.string.not_connected))
        val pictures = staged.filterIsInstance<DraftPicture>()
        val files = staged.filterIsInstance<DraftFile>()
        if (files.isEmpty() && pictures.size == 1) {
            model.sessions.act("session.picture", session, fields("path" to pictures[0].file.absolutePath))
        } else if (staged.isNotEmpty()) {
            model.sessions.act("session.files", session, fields("paths" to staged.map { it.file.absolutePath }))
        }
        val trimmed = text.trim()
        if (trimmed.isNotEmpty()) {
            checkOwner()
            model.sessions.act(
                "session.input",
                session,
                fields("text" to if (staged.isNotEmpty()) " $trimmed" else trimmed, "enter" to false)
            )
        }
    }
    checkOwner()
    openSession(session.id)
}

private suspend fun waitUntil(timeoutMs: Long, condition: () -> Boolean): Boolean {
    val deadline = System.nanoTime() + timeoutMs * 1_000_000L
    while (true) {
        if (condition()) return true
        if (System.nanoTime() >= deadline) return false
        delay(50L)
    }
}
