package com.kodosi.mobile.notes

import android.content.Context
import android.util.Base64
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import com.kodosi.mobile.AppLanguage
import com.kodosi.mobile.runtime.flag
import com.kodosi.mobile.runtime.number
import com.kodosi.mobile.runtime.string
import com.kodosi.mobile.ui.ViewReply
import com.kodosi.mobile.ui.copyText
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive

/** What the app does for a page as long as the person has it open. */
internal class NotesActions(
    val lower: () -> Unit,
    /** Shows the chat of a session, or of Dosi without one, if there is one. Null where the app shows no chats. */
    val openChat: ((session: String?) -> Boolean)?,
    val newSession: (() -> Unit)?,
    val reportSketch: (() -> Unit)?,
    val share: (String) -> Unit,
    val openUrl: (String) -> Unit,
    val dialogs: NotesDialogs
)

/** The page of the notebook in its web view, and what the two say to each other. */
internal class NotesPage(
    context: Context,
    scope: CoroutineScope,
    private val send: (String) -> Unit,
    private val gone: (NotesPage) -> Unit
) : InkPage(context, scope, name = "notes") {
    var actions: NotesActions? = null
    var hasOverlay by mutableStateOf(false)
        private set
    private var leaving: Job? = null

    override fun options() = listOfNotNull(
        super.options(),
        "dates: ${JsonPrimitive(AppLanguage.dates(context))}",
        """close: () => tell("close")""",
        """overlay: open => tell("overlay", open)""",
        """copy: text => tell("copy", text)""",
        """openChat: session => ask("openChat", session)""".takeIf { actions?.openChat != null },
        """reportSketch: () => tell("reportSketch")""".takeIf { actions?.reportSketch != null },
        """newSession: () => tell("newSession")""".takeIf { actions?.newSession != null },
        """share: ({text}) => tell("share", text)""",
        """openUrl: url => tell("openUrl", url)""",
        """pickFile: most => ask("pickFile", most)""",
        """readClipboardImage: () => ask("readClipboardImage")""",
        """importMarkdown: most => ask("importMarkdown", most)""",
        """saveFile: file => tell("saveFile", file)"""
    ).joinToString()

    override fun receive(message: JsonObject) {
        val text = message.string("data")
        when (message.string("type")) {
            "frame" -> text?.let(send)
            "close" -> actions?.lower()
            "reportSketch" -> actions?.reportSketch?.invoke()
            "newSession" -> actions?.newSession?.invoke()
            "overlay" -> hasOverlay = shown && message.flag("data")
            "copy" -> text?.let { context.copyText(it) }
            "share" -> text?.let { actions?.share(it) }
            "openUrl" -> text?.let { actions?.openUrl(it) }
            "saveFile" -> (message["data"] as? JsonObject)?.let(::save)
            "left" -> if (leaving != null) close()
            else -> super.receive(message)
        }
    }

    private fun save(file: JsonObject) {
        val name = file.string("name") ?: return
        val data = file.string("data") ?: return
        runCatching { Base64.decode(data, Base64.DEFAULT) }.getOrNull()?.let { actions?.dialogs?.saveFile(name, it) }
    }

    override fun request(message: JsonObject, reply: ViewReply) {
        val actions = actions ?: return reply.send("null")
        val most = message.number("data")?.toInt() ?: 0
        when (message.string("type")) {
            "openChat" -> reply.send((actions.openChat?.invoke(message.string("data")) == true).toString())
            "pickFile" -> actions.dialogs.attachFiles(most, reply)
            "importMarkdown" -> actions.dialogs.importNotes(most, reply)
            "readClipboardImage" -> scope.launch { reply.send(NotesFiles(context).clipboardPicture()) }
            else -> reply.send("null")
        }
    }

    override fun unloaded() {
        hasOverlay = false
        super.unloaded()
    }

    override fun hide() {
        hasOverlay = false
        super.hide()
    }

    override fun reloaded(crashed: Boolean) {
        if (leaving != null) close()
    }

    fun leave() {
        if (closed || leaving != null) return
        actions = null
        hide()
        unbind()
        if (!ready) return close()
        leaving = scope.launch {
            delay(LEAVE_MILLIS)
            close()
        }
        call("save().then(() => notesNative.postMessage('{\"type\":\"left\"}'))")
    }

    fun abandon() {
        actions?.lower()
        close()
    }

    override fun close() {
        if (closed) return
        leaving?.cancel()
        super.close()
        gone(this)
    }
}

private const val LEAVE_MILLIS = 2_000L
