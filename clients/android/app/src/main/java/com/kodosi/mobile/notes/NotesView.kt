package com.kodosi.mobile.notes

import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.graphics.Rect
import android.graphics.RectF
import android.net.Uri
import android.provider.OpenableColumns
import android.util.Base64
import android.view.InputDevice
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.net.toUri
import androidx.lifecycle.compose.LifecycleStartEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.kodosi.mobile.AgentPictures
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.SentFiles
import com.kodosi.mobile.account.AccountState
import com.kodosi.mobile.chat.ChatAttachments
import com.kodosi.mobile.chat.DraftPicture
import com.kodosi.mobile.chat.DraftThumbnailSide
import com.kodosi.mobile.dosi.DosiState
import com.kodosi.mobile.dosi.computer
import com.kodosi.mobile.reachOnyx
import com.kodosi.mobile.runtime.CommandSink
import com.kodosi.mobile.runtime.RuntimeEvent
import com.kodosi.mobile.runtime.RuntimeJson
import com.kodosi.mobile.runtime.decimal
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.runtime.flag
import com.kodosi.mobile.runtime.number
import com.kodosi.mobile.runtime.string
import com.kodosi.mobile.sessions.NewSessionRequest
import com.kodosi.mobile.sessions.NewSessionSheet
import com.kodosi.mobile.sessions.ProgramStatus
import com.kodosi.mobile.sessions.RuntimeSession
import com.kodosi.mobile.sessions.SessionFace
import com.kodosi.mobile.sessions.labelResource
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.Elevation
import com.kodosi.mobile.ui.ErrorNote
import com.kodosi.mobile.ui.KodosiTextButton
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.LocalLinkOpener
import com.kodosi.mobile.ui.Radius
import com.kodosi.mobile.ui.ViewHost
import com.kodosi.mobile.ui.ViewReply
import com.kodosi.mobile.ui.launchExternal
import com.kodosi.mobile.ui.raised
import com.kodosi.mobile.ui.reducedMotion
import java.time.LocalDate
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.floatOrNull

@Composable
fun NotesKey(open: () -> Unit, modifier: Modifier = Modifier) {
    KodosiTextButton(onClick = open, modifier = modifier) {
        AppIcon(AppSymbol.NOTES, tint = KodosiTheme.colors.inkMuted)
        Spacer(Modifier.width(6.dp))
        Text(stringResource(R.string.notes))
    }
}

@Composable
fun NotesScreen(model: AppModel, openDraft: ((String?) -> Unit)? = null, lower: () -> Unit) {
    val title = stringResource(R.string.notes)
    val colors = KodosiTheme.colors
    val notebook by model.notes.notebook.collectAsStateWithLifecycle()
    Box(Modifier.fillMaxSize().background(colors.surface).safeDrawingPadding().semantics { paneTitle = title }) {
        key(notebook) {
            remember { model.notes.open() }?.let { NotesPageView(model, it, openDraft, lower) }
        }
    }
}

@Composable
private fun NotesPageView(model: AppModel, page: NotesPage, openDraft: ((String?) -> Unit)?, lower: () -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val colors = KodosiTheme.colors
    val still = reducedMotion()
    val paper = colors.paper
    val displayDensity = LocalResources.current.displayMetrics.density
    val textScale = with(LocalDensity.current) { fontScale * (density / displayDensity) }
    val sessionsState by model.sessions.state.collectAsStateWithLifecycle()
    val dosiState by model.dosi.state.collectAsStateWithLifecycle()
    val accountState by model.account.state.collectAsStateWithLifecycle()
    val lowering by rememberUpdatedState(lower)
    val open by rememberUpdatedState(openDraft)
    val side by rememberUpdatedState(with(LocalDensity.current) { DraftThumbnailSide.roundToPx() })
    val links by rememberUpdatedState(LocalLinkOpener.current)
    val invalidLink by rememberUpdatedState(stringResource(R.string.invalid_link))
    var starting by remember(page, accountState.userId) { mutableStateOf(false) }
    var startedChat by remember(page, accountState.userId) { mutableStateOf<String?>(null) }
    if (starting && openDraft != null && accountState.isReady) {
        NewSessionSheet(model, NewSessionRequest(chatOnly = true), dismiss = { starting = false }) {
            startedChat = it
        }
    }

    val computer = dosiState.notesComputer(accountState)
    val targetsJson = remember(
        openDraft != null,
        accountState.isReady,
        startedChat,
        sessionsState.sessions,
        dosiState.busy,
        computer
    ) {
        if (openDraft == null || !accountState.isReady) return@remember "[]"
        buildTargetsJson(context, sessionsState.sessions, dosiState.busy, computer?.name, startedChat)
    }

    val picker = remember(page) { NotesPicker<FileRequest>() }
    val saver = remember(page) { NotesPicker<ByteArray>() }
    val pickFiles = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris ->
        val request = picker.take() ?: return@rememberLauncherForActivityResult
        scope.launch {
            val encoded = withContext(Dispatchers.IO) {
                if (request.markdown) readImportedDocs(context, uris) else readPickedFiles(context, uris)
            }
            request.reply.send(encoded)
        }
    }

    val saveDoc = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("*/*")) { uri ->
        val pending = saver.take()
        if (uri != null && pending != null) {
            model.notes.export(uri, pending) { model.notify(it) }
        }
    }

    LaunchedEffect(page, targetsJson) {
        page.setTargets(targetsJson)
    }

    DisposableEffect(page) {
        page.bind(context)
        page.lower = { lowering() }
        if (openDraft != null) page.onNewSession = { starting = true }
        page.onSend = { reply, targetId, payload ->
            scope.launch {
                val route = open
                val ok = route != null && page.shown &&
                    sendFromNotes(model, context, side, targetId, payload, startedChat, route)
                reply.send(ok.toString())
            }
        }
        page.onShare = { text ->
            val shareIntent = Intent(Intent.ACTION_SEND)
                .setType("text/plain")
                .putExtra(Intent.EXTRA_TEXT, text)
            val chooser = Intent.createChooser(shareIntent, null).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            if (!context.launchExternal(chooser)) model.notify(model.words.didNotWork)
        }
        page.onOpenUrl = { url ->
            when (url.toUri().scheme?.lowercase()) {
                "http", "https" -> links.open(url)
                else -> model.notify(invalidLink)
            }
        }
        page.onPickFile = { markdown, reply ->
            val types = if (markdown) arrayOf("text/markdown", "text/plain", "*/*") else arrayOf("*/*")
            if (!picker.launch(FileRequest(markdown, reply)) { pickFiles.launch(types) }) {
                reply.send("[]")
                model.notify(model.words.didNotWork)
            }
        }
        page.onSaveFile = { name, bytes ->
            if (!saver.launch(bytes) { saveDoc.launch(name) }) model.notify(model.words.didNotWork)
        }
        onDispose { page.leave() }
    }
    LifecycleStartEffect(page) {
        page.show()
        onStopOrDispose { page.hide() }
    }
    BackHandler(page.hasOverlay) { page.dismiss() }
    if (page.stopped || page.problem != null) {
        Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
            Column(
                Modifier.padding(24.dp)
                    .raised(colors, RoundedCornerShape(Radius.sheet), elevation = Elevation.FLOATING)
                    .padding(24.dp),
                verticalArrangement = Arrangement.spacedBy(16.dp)
            ) {
                ErrorNote(stringResource(R.string.did_not_work))
                KodosiTextButton(onClick = page::retry) { Text(stringResource(R.string.try_again)) }
            }
        }
    } else {
        key(page.web) {
            AndroidView(
                factory = { ctx -> if (page.stylus) InkLayer(ctx, page.web, page) else page.web },
                modifier = Modifier.fillMaxSize(),
                update = {
                    page.paper = paper
                    page.textScale = textScale
                    page.restyle(colors, still)
                }
            )
        }
    }
}

private fun DosiState.notesComputer(account: AccountState) = if (connected &&
    account.online
) {
    computer(account)
} else {
    null
}

private fun RuntimeSession.notesTarget(startedChat: String?): String? {
    if (!isOwner || hidden || dosi || !agent.isAgent || !canOpen || status != RuntimeSession.Status.RUNNING) return null
    // Only a chat started here may be offered before its first live face arrives.
    val fresh = id == startedChat && !isConnected && face == null
    if (!fresh && (face == null || shownFace != SessionFace.CHAT)) return null
    return "chat:$id:$incarnationId:${agent.name.lowercase()}"
}

private fun buildTargetsJson(
    context: Context,
    sessions: List<RuntimeSession>,
    dosiBusy: Boolean,
    computer: String?,
    startedChat: String?
): String {
    val entries = buildList {
        if (computer != null) {
            add(
                fields(
                    "id" to "dosi",
                    "name" to "Dosi",
                    "subtitle" to computer,
                    "kind" to "dosi",
                    "state" to if (dosiBusy) "working" else "idle"
                )
            )
        }
        for (session in sessions) {
            val token = session.notesTarget(startedChat) ?: continue
            val parts = listOfNotNull(
                context.getString(session.agent.labelResource),
                session.hostName?.takeIf { it.isNotBlank() } ?: session.workingDir
            )
            val state = when {
                session.isWorking -> "working"
                session.needsUser -> "waiting"
                session.waitState == ProgramStatus.State.DONE -> "done"
                else -> "idle"
            }
            val target = fields(
                "id" to token,
                "name" to session.name,
                "subtitle" to parts.joinToString(" · "),
                "kind" to "session",
                "draftOnly" to !session.canControl,
                "state" to state
            )
            if (session.id == startedChat) add(0, target) else add(target)
        }
    }
    return JsonArray(entries).toString()
}

private suspend fun prepareInk(context: Context, ink: String, side: Int): DraftPicture? {
    if (ink.length > 4 * 1024 * 1024 || !ink.startsWith("iVBORw0KGgo")) return null
    val source = AgentPictures.file(context)
    return try {
        withContext(Dispatchers.IO) {
            SentFiles.keep(context)
            source.writeBytes(Base64.decode(ink, Base64.NO_WRAP))
        }
        ChatAttachments.picture(context, source, side, "ink.png")
    } catch (cancelled: CancellationException) {
        throw cancelled
    } catch (_: Exception) {
        null
    } finally {
        withContext(NonCancellable + Dispatchers.IO) { source.delete() }
    }
}

internal suspend fun sendFromNotes(
    model: AppModel,
    context: Context,
    side: Int,
    targetId: String,
    payload: JsonObject,
    startedChat: String? = null,
    openDraft: (String?) -> Unit
): Boolean {
    val clean = payload.string("text")?.trim().orEmpty()
    val immediate = payload.flag("immediate")
    val account = model.account.state.value.userId ?: return false
    if (clean.isEmpty()) return false
    val picture = if ("ink" in payload) {
        if (payload["immediate"] != JsonPrimitive(false)) return false
        prepareInk(context, payload.string("ink") ?: return false, side) ?: return false
    } else {
        null
    }
    var kept = false
    try {
        currentCoroutineContext().ensureActive()
        val current = model.account.state.value
        if (!current.isReady || current.userId != account) return false
        if (targetId == "dosi") {
            val computer = model.dosi.state.value.notesComputer(current) ?: return false
            if (immediate) {
                var ok = false
                model.runAction {
                    model.dosi.send(clean, computer)
                    ok = true
                }
                return ok
            }
            if (picture != null && !model.dosi.draft.attachments.add(picture)) return false
            kept = true
            model.dosi.ask(clean)
            openDraft(null)
            return true
        }
        val session = model.sessions.state.value.sessions.firstOrNull { it.notesTarget(startedChat) == targetId }
            ?: return false
        if (!session.canControl && payload["immediate"] != JsonPrimitive(false)) return false
        val chat = model.canvas.chat(session.id)
        if (immediate) return chat.sendStandalone(clean, session.agent.name.lowercase() to session.incarnationId)
        if (picture != null && !chat.attachments.add(picture)) return false
        kept = true
        chat.write(clean)
        openDraft(session.id)
        return true
    } finally {
        if (!kept) picture?.discard()
    }
}

private fun readBounded(stream: java.io.InputStream, maxBytes: Int): ByteArray? {
    val out = java.io.ByteArrayOutputStream()
    val buf = ByteArray(8192)
    var total = 0
    while (true) {
        val n = stream.read(buf)
        if (n < 0) break
        total += n
        if (total > maxBytes) return null
        out.write(buf, 0, n)
    }
    return out.toByteArray()
}

private fun queryNameAndSize(context: Context, uri: Uri): Pair<String, Long> {
    var name = uri.lastPathSegment?.substringAfterLast('/') ?: "file"
    var size = -1L
    context.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE), null, null, null)
        ?.use { cursor ->
            if (cursor.moveToFirst()) {
                val nIdx = cursor.getColumnIndex(OpenableColumns.DISPLAY_NAME)
                val sIdx = cursor.getColumnIndex(OpenableColumns.SIZE)
                if (nIdx >= 0) cursor.getString(nIdx)?.let { name = it }
                if (sIdx >= 0 && !cursor.isNull(sIdx)) size = cursor.getLong(sIdx)
            }
        }
    return name to size
}

private fun readPickedFiles(context: Context, uris: List<Uri>): String {
    var budget = 10 * 1024 * 1024
    val list = uris.take(20).mapNotNull { uri ->
        runCatching {
            val (name, reportedSize) = queryNameAndSize(context, uri)
            val mime = context.contentResolver.getType(uri) ?: "application/octet-stream"
            val isImage = mime.startsWith("image/")
            val maxRead = minOf(budget, if (isImage) 4 * 1024 * 1024 else 22 * 1024)
            if (maxRead <= 0) return@runCatching null
            if (reportedSize > maxRead) return@runCatching null
            val bytes = context.contentResolver.openInputStream(uri)?.use { readBounded(it, maxRead) }
                ?: return@runCatching null
            budget -= bytes.size
            val map = linkedMapOf<String, JsonElement>(
                "name" to JsonPrimitive(name),
                "mime" to JsonPrimitive(mime),
                "size" to JsonPrimitive(bytes.size.toLong()),
                "data" to JsonPrimitive(Base64.encodeToString(bytes, Base64.NO_WRAP))
            )
            JsonObject(map)
        }.getOrNull()
    }
    return JsonArray(list).toString()
}

private fun readClipboardImageJson(context: Context, uri: Uri): String? {
    val maxBytes = 25 * 1024 * 1024
    val item = runCatching {
        val (name, reportedSize) = queryNameAndSize(context, uri)
        val mime = context.contentResolver.getType(uri) ?: return@runCatching null
        if (!mime.startsWith("image/") || reportedSize > maxBytes) return@runCatching null
        val bytes = context.contentResolver.openInputStream(uri)?.use { readBounded(it, maxBytes) }
            ?: return@runCatching null
        val map = linkedMapOf<String, JsonElement>(
            "name" to JsonPrimitive(name.ifEmpty { "pasted.png" }),
            "mime" to JsonPrimitive(mime),
            "size" to JsonPrimitive(bytes.size.toLong()),
            "data" to JsonPrimitive(Base64.encodeToString(bytes, Base64.NO_WRAP))
        )
        JsonObject(map)
    }.getOrNull()
    return item?.toString()
}

private fun readImportedDocs(context: Context, uris: List<Uri>): String {
    var budget = 2 * 1024 * 1024
    val list = uris.take(20).mapNotNull { uri ->
        runCatching {
            val (name, reportedSize) = queryNameAndSize(context, uri)
            val maxRead = minOf(budget, 256 * 1024)
            if (maxRead <= 0 || reportedSize > maxRead) return@runCatching null
            val bytes = context.contentResolver.openInputStream(uri)?.use { readBounded(it, maxRead) }
                ?: return@runCatching null
            budget -= bytes.size
            fields("name" to name, "text" to bytes.toString(Charsets.UTF_8))
        }.getOrNull()
    }
    return JsonArray(list).toString()
}

private class FileRequest(val markdown: Boolean, val reply: ViewReply)

// The system returns just a URI (or list), without an ID for the caller.
// Never give another operation the result of a picker that is still open.
internal class NotesPicker<T : Any> {
    private var pending: T? = null

    fun launch(value: T, open: () -> Unit): Boolean {
        if (pending != null) return false
        pending = value
        try {
            open()
            return true
        } catch (_: ActivityNotFoundException) {
            // Some readers do not include a document picker.
        } catch (_: SecurityException) {
            // Managed devices may disable document providers.
        }
        pending = null
        return false
    }

    fun take(): T? = pending.also { pending = null }
}

internal class NotesPages(
    private val context: Context,
    private val commands: CommandSink,
    private val scope: CoroutineScope
) {
    private val pages = mutableSetOf<NotesPage>()

    val notebook: StateFlow<Long?>
        field = MutableStateFlow<Long?>(null)

    fun open(): NotesPage? {
        val opened = notebook.value ?: return null
        return NotesPage(context, scope, { send(opened, it) }) { pages.remove(it) }.also { pages.add(it) }
    }

    fun receive(event: RuntimeEvent) {
        when (event.type) {
            "notes.frame" -> event.string("frame")?.let { frame -> pages.toList().forEach { it.deliver(frame) } }
            "notes.state" -> turn(event.payload.number("notebook"))
        }
    }

    /** Puts the words at the end of today's page. */
    fun add(words: String) {
        val opened = notebook.value ?: return
        send(opened, fields("type" to "add", "day" to LocalDate.now().toString(), "text" to words).toString())
    }

    // The system picker can outlive this composition. Finish an accepted
    // export in the app scope even when the notebook is put away.
    fun export(uri: Uri, bytes: ByteArray, failed: (String) -> Unit) {
        scope.launch {
            val saved = withContext(Dispatchers.IO) {
                runCatching {
                    checkNotNull(context.contentResolver.openOutputStream(uri, "wt")).use { it.write(bytes) }
                }.isSuccess
            }
            if (!saved) failed(context.getString(R.string.notes_export_failed))
        }
    }

    fun renewAfterLoss() = pages.toList().forEach(NotesPage::renew)

    fun reset() = turn(null)

    private fun turn(named: Long?) {
        if (named == notebook.value) return
        notebook.value = named
        pages.toList().forEach { if (named == null) it.abandon() else it.close() }
    }

    private fun send(notebook: Long, frame: String) =
        commands.perform("notes.send", fields("notebook" to notebook, "frame" to frame))
}

internal class NotesPage(
    context: Context,
    scope: CoroutineScope,
    private val send: (String) -> Unit,
    private val gone: (NotesPage) -> Unit
) : ViewHost(context, scope, name = "notes", bundle = "notes", zoom = 100) {
    var lower: () -> Unit = {}
    var onNewSession: (() -> Unit)? = null
    var onSend: (ViewReply, String, JsonObject) -> Unit = { reply, _, _ -> reply.send("false") }
    var onShare: (String) -> Unit = {}
    var onOpenUrl: (String) -> Unit = {}
    var onPickFile: (Boolean, ViewReply) -> Unit = { _, reply -> reply.send("[]") }
    var onSaveFile: (String, ByteArray) -> Unit = { _, _ -> }

    var shown = false
        private set
    var hasOverlay by mutableStateOf(false)
        private set
    private var leaving: Job? = null
    private var targetsJson: String = "[]"
    private var stroke = 0

    // A visual state callback can outlive the layer that requested it.
    fun nextStroke(): Int = ++stroke

    val stylus = InputDevice.getDeviceIds().any {
        InputDevice.getDevice(it)?.supportsSource(InputDevice.SOURCE_STYLUS) ==
            true
    }
    val onyx = stylus && reachOnyx()
    var paper = false
        set(value) {
            if (field == value) return
            field = value
            layer?.updatePrediction()
        }
    var textScale = context.resources.configuration.fontScale
        set(value) {
            if (field == value) return
            field = value
            call("rescale($value)")
        }

    var ink: InkState? = null
        private set
    var layer: InkLayer? = null

    override fun options() = listOfNotNull(
        "scale: $textScale",
        "targets: $targetsJson",
        """close: () => tell("close")""",
        """overlay: open => tell("overlay", open)""",
        """copy: text => tell("copy", text)""",
        """send: (targetId, payload) => ask("send", {targetId, payload})""",
        """newSession: () => tell("newSession")""".takeIf { onNewSession != null },
        """share: payload => tell("share", JSON.stringify(payload))""",
        """openUrl: url => tell("openUrl", url)""",
        """pickFile: () => ask("pickFile")""",
        """readClipboardImage: () => ask("readClipboardImage")""",
        """importMarkdown: () => ask("importMarkdown")""",
        """saveFile: file => tell("saveFile", JSON.stringify(file))""",
        """ink: { penFirst: $onyx, update: state => tell("ink", state) }""".takeIf { stylus }
    ).joinToString()

    override fun receive(message: JsonObject) {
        when (message.string("type")) {
            "frame" -> message.string("data")?.let(send)

            "close" -> lower()

            "newSession" -> if (shown) onNewSession?.invoke()

            "overlay" -> hasOverlay = shown && message.flag("data")

            "copy" -> message.string("data")?.let(::copy)

            "share" -> message.string("data")?.let { raw ->
                val obj = runCatching { RuntimeJson.parseToJsonElement(raw) as? JsonObject }.getOrNull() ?: return
                obj.string("text")?.let(onShare)
            }

            "openUrl" -> message.string("data")?.let(onOpenUrl)

            "saveFile" -> message.string("data")?.let { raw ->
                val obj = runCatching { RuntimeJson.parseToJsonElement(raw) as? JsonObject }.getOrNull() ?: return
                val name = obj.string("name") ?: return
                val data = obj.string("data") ?: return
                runCatching { Base64.decode(data, Base64.DEFAULT) }.getOrNull()?.let { onSaveFile(name, it) }
            }

            "left" -> if (leaving != null) close()

            "ink" -> {
                ink = if (shown) message.string("data")?.let(InkState::of) else null
                layer?.inked()
            }
        }
    }

    private fun clearInk() {
        ink = null
        layer?.inked()
    }

    override fun unloaded() {
        hasOverlay = false
        clearInk()
    }

    fun dismiss() = call("dismiss()")

    fun setTargets(json: String) {
        if (json == targetsJson) return
        targetsJson = json
        call("setTargets(JSON.parse(${JsonPrimitive(json)}))")
    }

    override fun request(message: JsonObject, reply: ViewReply) {
        if (leaving != null) return reply.send("null")
        when (message.string("type")) {
            "send" -> {
                val obj = message["data"] as? JsonObject ?: return reply.send("false")
                val targetId = obj.string("targetId") ?: return reply.send("false")
                val payload = obj["payload"] as? JsonObject ?: return reply.send("false")
                onSend(reply, targetId, payload)
            }

            "pickFile" -> onPickFile(false, reply)

            "importMarkdown" -> onPickFile(true, reply)

            "readClipboardImage" -> {
                val clip = try {
                    context.getSystemService(ClipboardManager::class.java)?.primaryClip
                } catch (_: SecurityException) {
                    null
                } ?: return reply.send("null")
                scope.launch {
                    val image = withContext(Dispatchers.IO) {
                        (0 until clip.itemCount).firstNotNullOfOrNull { index ->
                            val uri = clip.getItemAt(index).uri ?: return@firstNotNullOfOrNull null
                            readClipboardImageJson(context, uri)
                        }
                    }
                    reply.send(image ?: "null")
                }
            }

            else -> reply.send("null")
        }
    }

    fun penDown(x: Float, y: Float) = call("pen.down($x, $y)")

    fun penUp(number: Int, flat: String, straight: Boolean, erasing: Boolean, panel: Rect?) {
        val target = layer
        call("pen.up([$flat], $straight, $erasing)") { result ->
            if (target == null || layer !== target) return@call
            val erased = if (result?.startsWith("[") == true) {
                InkState.rect(RuntimeJson.parseToJsonElement(result))
            } else {
                null
            }
            target.applied(number, panel, result == "true", erased)
        }
    }

    fun penCancel() = call("pen.cancel()")

    override fun booted() {
        call("setTargets(JSON.parse(${JsonPrimitive(targetsJson)}))")
        if (shown) call("show()")
    }

    override fun reloaded(crashed: Boolean) {
        if (leaving != null) close()
    }

    fun deliver(message: String) = call("deliver(${JsonPrimitive(message)})")

    fun show() {
        if (shown) return
        shown = true
        layer?.inked()
        call("show()")
    }

    fun hide() {
        if (!shown) return
        shown = false
        unloaded()
        call("hide()")
    }

    fun renew() {
        if (shown) call("reopen()")
    }

    fun leave() {
        if (closed || leaving != null) return
        lower = {}
        onNewSession = null
        onSend = { reply, _, _ -> reply.send("false") }
        onShare = {}
        onOpenUrl = {}
        onPickFile = { _, reply -> reply.send("[]") }
        onSaveFile = { _, _ -> }
        hide()
        unbind()
        if (!ready) {
            close()
            return
        }
        leaving = scope.launch {
            delay(LEAVE_MILLIS)
            close()
        }
        call("afterSaves(() => notesNative.postMessage('{\"type\":\"left\"}'))")
    }

    fun abandon() {
        lower()
        close()
    }

    override fun close() {
        if (closed) return
        leaving?.cancel()
        super.close()
        gone(this)
    }

    private fun copy(text: String) {
        context.getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText("", text))
    }
}

internal enum class InkTool { PEN, FINELINER, MARKER, LINE, ERASER, WEB }

internal class InkState(
    val areas: List<RectF>,
    val holes: List<RectF>,
    val scale: Float,
    val unit: Double,
    val width: Double,
    val color: Int,
    val tool: InkTool
) {
    val pixels = (width * unit * scale).toFloat()
    val androidInk = tool != InkTool.ERASER && tool != InkTool.WEB

    companion object {
        fun of(json: String): InkState? {
            val state = runCatching { RuntimeJson.parseToJsonElement(json) as? JsonObject }.getOrNull() ?: return null
            val areas = rects(state["areas"]).takeIf { it.isNotEmpty() } ?: return null
            return InkState(
                areas = areas,
                holes = rects(state["holes"]),
                scale = state.decimal("scale")?.toFloat()?.takeIf { it > 0 } ?: return null,
                unit = state.decimal("unit")?.takeIf { it > 0 } ?: return null,
                width = state.decimal("width")?.takeIf { it > 0 } ?: return null,
                color = state.number("color")?.toInt() ?: return null,
                tool = when (state.string("tool")) {
                    "pen" -> InkTool.PEN
                    "fineliner" -> InkTool.FINELINER
                    "marker" -> InkTool.MARKER
                    "line" -> InkTool.LINE
                    "eraser" -> InkTool.ERASER
                    else -> InkTool.WEB
                }
            )
        }

        private fun rects(element: JsonElement?) = (element as? JsonArray).orEmpty().mapNotNull(::rect)

        fun rect(element: JsonElement?): RectF? {
            val (left, top, width, height) = (element as? JsonArray)?.takeIf { it.size == 4 }?.map {
                (it as? JsonPrimitive)?.floatOrNull?.takeIf(Float::isFinite) ?: return null
            } ?: return null
            return RectF(left, top, left + width, top + height)
        }
    }
}

private const val LEAVE_MILLIS = 2_000L
