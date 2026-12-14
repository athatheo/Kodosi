package com.kodosi.mobile.notes

import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.graphics.RectF
import android.net.Uri
import android.provider.OpenableColumns
import android.util.Base64
import android.view.InputDevice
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
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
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
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.net.toUri
import androidx.lifecycle.compose.LifecycleStartEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.AppPreferences
import com.kodosi.mobile.R
import com.kodosi.mobile.dosi.computer
import com.kodosi.mobile.runtime.CommandSink
import com.kodosi.mobile.runtime.RuntimeEvent
import com.kodosi.mobile.runtime.RuntimeJson
import com.kodosi.mobile.runtime.decimal
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.runtime.flag
import com.kodosi.mobile.runtime.number
import com.kodosi.mobile.runtime.string
import com.kodosi.mobile.sessions.ProgramStatus
import com.kodosi.mobile.sessions.RuntimeSession
import com.kodosi.mobile.sessions.SessionFace
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.Elevation
import com.kodosi.mobile.ui.ErrorNote
import com.kodosi.mobile.ui.IconTile
import com.kodosi.mobile.ui.KodosiDialog
import com.kodosi.mobile.ui.KodosiTextButton
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.LocalLinkOpener
import com.kodosi.mobile.ui.Radius
import com.kodosi.mobile.ui.SwitchRow
import com.kodosi.mobile.ui.TileTint
import com.kodosi.mobile.ui.ViewHost
import com.kodosi.mobile.ui.ViewReply
import com.kodosi.mobile.ui.launchExternal
import com.kodosi.mobile.ui.raised
import com.kodosi.mobile.ui.reducedMotion
import java.time.LocalDate
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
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
internal fun FastPenSwitch(preferences: AppPreferences, enabled: Boolean) {
    SwitchRow(
        stringResource(R.string.boox_fast_pen),
        enabled,
        { on -> preferences.update { it.copy(booxFastPen = on) } },
        leading = { IconTile(AppSymbol.PENCIL, TileTint.graphite) },
        subtitle = stringResource(R.string.boox_fast_pen_description)
    )
}

@Composable
fun NotesScreen(model: AppModel, lower: () -> Unit) {
    val title = stringResource(R.string.notes)
    val colors = KodosiTheme.colors
    Box(Modifier.fillMaxSize().background(colors.surface).safeDrawingPadding().semantics { paneTitle = title }) {
        NotesView(model, lower)
    }
}

@Composable
private fun NotesView(model: AppModel, lower: () -> Unit) {
    val notebook by model.notes.notebook.collectAsStateWithLifecycle()
    key(notebook) {
        remember { model.notes.open() }?.let { NotesPageView(model, it, lower) }
    }
}

@Composable
private fun NotesPageView(model: AppModel, page: NotesPage, lower: () -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val colors = KodosiTheme.colors
    val still = reducedMotion()
    val paper = colors.paper
    val textScale = LocalDensity.current.fontScale
    var penSettings by rememberSaveable { mutableStateOf(false) }
    val preferences by model.preferences.state.collectAsStateWithLifecycle()
    val sessionsState by model.sessions.state.collectAsStateWithLifecycle()
    val dosiState by model.dosi.state.collectAsStateWithLifecycle()
    val accountState by model.account.state.collectAsStateWithLifecycle()
    val lowering by rememberUpdatedState(lower)
    val links by rememberUpdatedState(LocalLinkOpener.current)
    val invalidLink by rememberUpdatedState(stringResource(R.string.invalid_link))

    val targetsJson = remember(
        sessionsState.sessions,
        dosiState.snapshot,
        dosiState.device,
        dosiState.connected,
        accountState.online,
        accountState.computers
    ) {
        val dosiAvailable = dosiState.connected && accountState.online && dosiState.computer(accountState) != null
        buildTargetsJson(sessionsState.sessions, dosiState.busy, dosiAvailable)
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
        page.onPenSettings = { penSettings = true }
        page.onSend = { reply, targetId, text, immediate ->
            scope.launch {
                val ok = sendToTarget(model, targetId, text, immediate) { lowering() }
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
    if (penSettings && page.stylus && BooxPen.available) {
        KodosiDialog(
            onDismissRequest = { penSettings = false },
            title = { Text(stringResource(R.string.notes)) },
            text = {
                Column(Modifier.verticalScroll(rememberScrollState())) {
                    FastPenSwitch(model.preferences, preferences.booxFastPen)
                }
            },
            confirmButton = {
                KodosiTextButton(onClick = { penSettings = false }) { Text(stringResource(R.string.close)) }
            }
        )
    }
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
                    page.booxFastPen = preferences.booxFastPen
                    page.textScale = textScale
                    page.restyle(colors, still)
                }
            )
        }
    }
}

private fun buildTargetsJson(sessions: List<RuntimeSession>, dosiBusy: Boolean, dosiAvailable: Boolean): String {
    val entries = buildList {
        if (dosiAvailable) {
            add(
                fields(
                    "id" to "dosi",
                    "name" to "Dosi",
                    "kind" to "dosi",
                    "state" to if (dosiBusy) "working" else "idle"
                )
            )
        }
        for (session in sessions) {
            if (
                !session.canControl || !session.isOwner || session.hidden || session.dosi ||
                !session.agent.isAgent || session.face == null || session.shownFace != SessionFace.CHAT
            ) {
                continue
            }
            val parts = listOfNotNull(
                session.program?.takeIf { it.isNotBlank() },
                session.hostName?.takeIf { it.isNotBlank() }
            )
            val subtitle = parts.joinToString(" · ").ifEmpty { session.workingDir.orEmpty() }
            val state = when {
                session.isWorking -> "working"
                session.waitState == ProgramStatus.State.BLOCKED -> "waiting"
                session.waitState == ProgramStatus.State.DONE -> "done"
                else -> "idle"
            }
            val token = "chat:${session.id}:${session.incarnationId}:${session.agent.name.lowercase()}"
            add(
                fields(
                    "id" to token,
                    "name" to session.name,
                    "subtitle" to subtitle,
                    "kind" to "session",
                    "state" to state
                )
            )
        }
    }
    return JsonArray(entries).toString()
}

private suspend fun sendToTarget(
    model: AppModel,
    targetId: String,
    text: String,
    immediate: Boolean,
    lower: () -> Unit
): Boolean {
    val clean = text.trim()
    if (clean.isEmpty()) return false
    if (targetId == "dosi") {
        val computer = model.dosi.state.value.computer(model.account.state.value)
        if (immediate) {
            if (computer == null) return false
            var ok = false
            model.runAction {
                model.dosi.send(clean, computer)
                ok = true
            }
            return ok
        }
        model.dosi.ask(clean)
        lower()
        return true
    }
    val parts = targetId.split(":", limit = 4)
    if (parts.size != 4 || parts[0] != "chat") return false
    val sessionId = parts[1]
    val expectedIncarnation = parts[2]
    val expectedAgent = parts[3]
    val session = model.sessions.session(sessionId) ?: return false
    if (
        !session.canControl || !session.isOwner ||
        session.incarnationId != expectedIncarnation ||
        !session.agent.isAgent || session.agent.name.lowercase() != expectedAgent ||
        session.shownFace != SessionFace.CHAT || session.face == null
    ) {
        return false
    }
    val chat = model.canvas.chat(session.id)
    if (immediate) return chat.sendStandalone(clean, expectedAgent to expectedIncarnation)
    chat.write(clean)
    lower()
    return true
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
    var onPenSettings: () -> Unit = {}
    var onSend: (ViewReply, String, String, Boolean) -> Unit = { reply, _, _, _ -> reply.send("false") }
    var onShare: (String) -> Unit = {}
    var onOpenUrl: (String) -> Unit = {}
    var onPickFile: (Boolean, ViewReply) -> Unit = { _, reply -> reply.send("[]") }
    var onSaveFile: (String, ByteArray) -> Unit = { _, _ -> }

    private var shown = false
    private var leaving: Job? = null
    private var targetsJson: String = "[]"
    private var stroke = 0

    // A late drawn message may reach a new layer after rotation.
    fun nextStroke(): Int = ++stroke

    val stylus = InputDevice.getDeviceIds().any {
        InputDevice.getDevice(it)?.supportsSource(InputDevice.SOURCE_STYLUS) ==
            true
    }
    var paper = false
        set(value) {
            if (field == value) return
            field = value
            layer?.updatePrediction()
        }
    var booxFastPen = false
        set(value) {
            if (field == value) return
            field = value
            if (!value) layer?.stopFastPen()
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
        """copy: text => tell("copy", text)""",
        """send: (targetId, payload) => ask("send", {targetId, payload})""",
        """share: payload => tell("share", JSON.stringify(payload))""",
        """openUrl: url => tell("openUrl", url)""",
        """pickFile: () => ask("pickFile")""",
        """readClipboardImage: () => ask("readClipboardImage")""",
        """importMarkdown: () => ask("importMarkdown")""",
        """saveFile: file => tell("saveFile", JSON.stringify(file))""",
        if (stylus && BooxPen.available) {
            val label = JsonPrimitive(context.getString(R.string.boox_fast_pen))
            """penSettings: { label: $label, open: () => tell("penSettings") }"""
        } else {
            null
        },
        """ink: state => tell("ink", state)""".takeIf { stylus },
        """drawn: stroke => tell("drawn", stroke)""".takeIf { stylus }
    ).joinToString()

    override fun receive(message: JsonObject) {
        when (message.string("type")) {
            "frame" -> message.string("data")?.let(send)

            "close" -> lower()

            "penSettings" -> if (shown && stylus && BooxPen.available) onPenSettings()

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

            "drawn" -> message.number("data")?.let { layer?.dry(it.toInt()) }
        }
    }

    private fun clearInk() {
        ink = null
        layer?.inked()
    }

    override fun unloaded() = clearInk()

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
                val text = payload.string("text") ?: return reply.send("false")
                onSend(reply, targetId, text, payload.flag("immediate"))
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

    fun penUp(number: Int, points: List<PenPoint>, straight: Boolean, scale: Float) {
        val flat = strokeSamples(points, scale)
        call("pen.up($number, [$flat], $straight)")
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
        call("show()")
    }

    fun hide() {
        if (!shown) return
        shown = false
        clearInk()
        call("hide()")
    }

    fun renew() {
        if (shown) call("reopen()")
    }

    fun leave() {
        if (closed || leaving != null) return
        lower = {}
        onPenSettings = {}
        onSend = { reply, _, _, _ -> reply.send("false") }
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

internal class InkState(
    val areas: List<RectF>,
    val holes: List<RectF>,
    val scale: Float,
    val unit: Double,
    val width: Double,
    val color: Int
) {
    companion object {
        fun of(json: String): InkState? {
            val state = runCatching { RuntimeJson.parseToJsonElement(json) as? JsonObject }.getOrNull() ?: return null
            val areas = rects(state["areas"]).takeIf { it.isNotEmpty() } ?: return null
            val color = state.string("color")?.removePrefix("#")?.toIntOrNull(16) ?: return null
            return InkState(
                areas = areas,
                holes = rects(state["holes"]),
                scale = state.decimal("scale")?.toFloat()?.takeIf { it > 0 } ?: return null,
                unit = state.decimal("unit")?.takeIf { it > 0 } ?: return null,
                width = state.decimal("width")?.takeIf { it > 0 } ?: return null,
                color = (0xFF shl 24) or (color and 0xFFFFFF)
            )
        }

        private fun rects(element: JsonElement?) = (element as? JsonArray).orEmpty().mapNotNull { rect ->
            val (left, top, width, height) = (rect as? JsonArray)?.mapNotNull { (it as? JsonPrimitive)?.floatOrNull }
                ?.takeIf { it.size == 4 } ?: return@mapNotNull null
            RectF(left, top, left + width, top + height)
        }
    }
}

private const val LEAVE_MILLIS = 2_000L
