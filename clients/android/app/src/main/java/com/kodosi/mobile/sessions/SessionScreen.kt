package com.kodosi.mobile.sessions

import android.content.Context
import android.content.res.Configuration
import android.net.Uri
import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.Crossfade
import androidx.compose.animation.EnterExitState
import androidx.compose.animation.SizeTransform
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.scaleOut
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsFocusedAsState
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.isImeVisible
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.clearText
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.keepScreenOn
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.navigation3.ui.LocalNavAnimatedContentScope
import com.kodosi.mobile.AgentPictures
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.SentFiles
import com.kodosi.mobile.account.ComputerPower
import com.kodosi.mobile.canvas.CanvasNotice
import com.kodosi.mobile.canvas.WindowControls
import com.kodosi.mobile.chat.SessionChatView
import com.kodosi.mobile.machines.computerSymbol
import com.kodosi.mobile.runtime.RuntimeFailure
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.ui.ActionIcon
import com.kodosi.mobile.ui.AgentMark
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.ButtonKind
import com.kodosi.mobile.ui.ButtonSize
import com.kodosi.mobile.ui.ConfirmDialog
import com.kodosi.mobile.ui.EmptyState
import com.kodosi.mobile.ui.HelperMarks
import com.kodosi.mobile.ui.KodosiButton
import com.kodosi.mobile.ui.KodosiMenu
import com.kodosi.mobile.ui.KodosiMenuItem
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.LocalScreenRefresh
import com.kodosi.mobile.ui.MarkActivity
import com.kodosi.mobile.ui.MessageComposer
import com.kodosi.mobile.ui.PageHeader
import com.kodosi.mobile.ui.ProgressCaption
import com.kodosi.mobile.ui.Radius
import com.kodosi.mobile.ui.ReconnectingNotice
import com.kodosi.mobile.ui.SegmentOption
import com.kodosi.mobile.ui.SegmentedPill
import com.kodosi.mobile.ui.StatusSign
import com.kodosi.mobile.ui.TextEntryDialog
import com.kodosi.mobile.ui.bezel
import com.kodosi.mobile.ui.colors
import com.kodosi.mobile.ui.compactIme
import com.kodosi.mobile.ui.fade
import com.kodosi.mobile.ui.raised
import com.kodosi.mobile.ui.rememberLocalNetworkGate
import com.kodosi.mobile.ui.snappy
import com.kodosi.mobile.ui.terminalTile
import java.io.File
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

@Composable
internal fun shownLook(host: TerminalLook): TerminalLook {
    val colors = KodosiTheme.colors
    return when {
        !colors.paper -> host
        colors.isDark -> TerminalLook.DARK
        else -> TerminalLook.LIGHT
    }
}

@Composable
fun SessionScreen(
    model: AppModel,
    sessionId: String,
    online: Boolean,
    back: () -> Unit,
    addFriend: () -> Unit,
    canvas: (String?) -> Unit,
    terminal: (String) -> Unit
) {
    val colors = KodosiTheme.colors
    val scope = rememberCoroutineScope()
    val session = remember(sessionId) {
        model.sessions.state.map { catalog -> catalog.sessions.firstOrNull { it.id == sessionId } }
    }.collectAsStateWithLifecycle(model.sessions.session(sessionId)).value
    val draft = rememberSaveable(sessionId, saver = TextFieldState.Saver) { TextFieldState() }
    var closingChat by remember(sessionId) { mutableStateOf(false) }
    if (session == null) {
        Column(Modifier.fillMaxSize().background(colors.surface).navigationBarsPadding()) {
            PageHeader(stringResource(R.string.sessions), back)
            Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                if (closingChat) {
                    ProgressCaption(stringResource(R.string.closing))
                } else {
                    EmptyState(stringResource(R.string.session_ended), symbol = AppSymbol.SESSIONS) {
                        KodosiButton(
                            stringResource(R.string.back_to_sessions),
                            onClick = back,
                            kind = ButtonKind.SECONDARY
                        )
                    }
                }
            }
        }
        return
    }
    val wakeGate = rememberLocalNetworkGate(
        model.preferences,
        R.string.local_network_wake_title,
        R.string.local_network_wake_reason,
        rememberDecline = false
    )
    val connection = remember(sessionId) { model.connection(sessionId) } ?: return
    val state by connection.state.collectAsStateWithLifecycle()
    val keptScreen by connection.showsKeptScreen.collectAsStateWithLifecycle()
    val openResults by model.sessions.openResults.collectAsStateWithLifecycle()
    val account by model.account.state.collectAsStateWithLifecycle()
    val epaper = colors.paper
    val look = shownLook(session.look)
    var view by remember { mutableStateOf<TerminalView?>(null) }
    var control by remember { mutableStateOf(false) }
    var selected by remember { mutableStateOf(false) }
    BackHandler(selected) { view?.endSelection() }
    val preferences by model.preferences.state.collectAsStateWithLifecycle()
    val chatting = session.shownFace == SessionFace.CHAT
    val chatShown = chatting && session.isConnected
    var finding by rememberSaveable(sessionId, chatShown) { mutableStateOf(false) }
    val news by model.canvas.news.collectAsStateWithLifecycle()
    var composing by rememberSaveable(sessionId) { mutableStateOf(false) }
    var submitting by remember(sessionId) { mutableStateOf(false) }
    var renaming by remember { mutableStateOf(false) }
    var closing by remember { mutableStateOf(false) }
    var sharing by remember { mutableStateOf(false) }
    var clipboardAnswer by remember(connection, chatShown, composing) { mutableStateOf<((String) -> Boolean)?>(null) }
    val context = LocalContext.current
    val links = com.kodosi.mobile.ui.LocalLinkOpener.current
    val keyboard = LocalSoftwareKeyboardController.current
    val focus = LocalFocusManager.current
    val composerFocus = remember { FocusRequester() }
    DisposableEffect(connection) { onDispose { model.keep(connection) } }
    LifecycleResumeEffect(connection) {
        model.notifications.showing(sessionId)
        connection.show(true)
        onPauseOrDispose {
            clipboardAnswer = null
            model.notifications.showing(null)
            connection.show(false)
        }
    }
    SideEffect(session) { connection.refresh() }
    LifecycleResumeEffect(composing, view, chatShown) {
        connection.inputFocus(!composing && !chatShown)
        val terminal = view
        terminal?.isFocusableInTouchMode = !composing && !chatShown
        val inputFocus = Runnable {
            if (composing) {
                terminal?.clearFocus()
                composerFocus.requestFocus()
            } else {
                terminal?.requestFocus()
            }
        }
        if (!chatShown) terminal?.post(inputFocus)
        onPauseOrDispose {
            terminal?.removeCallbacks(inputFocus)
            terminal?.isFocusableInTouchMode = false
            terminal?.clearFocus()
        }
    }

    val typing = WindowInsets.isImeVisible
    val closeComposer: () -> Unit = {
        composing = false
        keyboard?.hide()
    }
    BackHandler(composing && !chatShown && !typing, onBack = closeComposer)
    val landscape = LocalConfiguration.current.orientation == Configuration.ORIENTATION_LANDSCAPE
    val hideHeader = if (chatShown) compactIme() else typing && landscape
    val textSize = (if (LocalConfiguration.current.smallestScreenWidthDp >= 600) 14f else 12f) + preferences.textSize
    val awake = if (preferences.keepScreenOn) Modifier.keepScreenOn() else Modifier
    Column(Modifier.fillMaxSize().then(awake).background(colors.surface).statusBarsPadding().imePadding()) {
        if (!hideHeader) {
            Row(
                Modifier.fillMaxWidth().padding(horizontal = 4.dp, vertical = 2.dp),
                verticalAlignment = Alignment.CenterVertically
            ) {
                Box(Modifier.weight(1f)) {
                    Header(
                        session,
                        online,
                        model.account::retryConnection,
                        if (composing && !chatShown) closeComposer else back,
                        rename = { renaming = true },
                        showChanges = {
                            scope.launch { model.runAction { model.sessions.act("session.changes", session) } }
                        },
                        system = session.hostDeviceId?.let { account.power[it]?.system }
                    )
                }
                if (typing && !landscape && !composing && !chatShown) {
                    ActionIcon(
                        AppSymbol.COMPOSE,
                        R.string.compose,
                        { composing = true },
                        enabled = session.canControl
                    )
                }
                if (session.face != null || chatting) {
                    FaceSwitch(chatting) { shown ->
                        composing = false
                        focus.clearFocus()
                        keyboard?.hide()
                        model.sessions.pick(if (shown) SessionFace.CHAT else SessionFace.TERMINAL, sessionId)
                    }
                }
                if (!session.canvas?.partChanges().isNullOrEmpty()) {
                    ActionIcon(AppSymbol.CANVAS, R.string.canvas, { canvas(null) })
                }
                SessionActions(
                    model,
                    session,
                    view.takeUnless { chatShown },
                    back,
                    canvas,
                    { renaming = true },
                    { sharing = true },
                    { closing = true },
                    find = if (chatShown && !session.startingChat && !closingChat &&
                        session.status != RuntimeSession.Status.CLOSING
                    ) {
                        ({ finding = true })
                    } else {
                        null
                    }
                )
            }
        }
        news[sessionId]?.let { key ->
            CanvasNotice(session, key, open = { canvas(key) }, dismiss = { model.canvas.saw(session) })
        }
        if (closingChat || (chatting && session.status == RuntimeSession.Status.CLOSING)) {
            ProgressCaption(stringResource(R.string.closing), Modifier.weight(1f).fillMaxWidth())
        } else if (chatShown && session.startingChat) {
            ProgressCaption(stringResource(R.string.loading), Modifier.weight(1f).fillMaxWidth())
        } else if (chatShown) {
            SessionChatView(model, session, terminal, canvas, finding, {
                finding = false
            }, Modifier.weight(1f).fillMaxWidth())
        } else {
            Box(
                Modifier
                    .weight(1f)
                    .fillMaxWidth()
                    .padding(horizontal = 10.dp)
                    .terminalTile(colors, look = look.colors)
                    .clip(RoundedCornerShape(Radius.tile))
            ) {
                AndroidView(
                    factory = { context ->
                        TerminalView(context, connection, scope, epaper).also { created ->
                            created.onControlChanged = { control = it }
                            created.onSelectionChanged = { selected = it }
                            created.onClipboardRead = { clipboardAnswer = it }
                            created.onFailure = { model.notify(model.words.didNotWork) }
                            view = created
                        }
                    },
                    onRelease = { if (view === it) view = null },
                    update = {
                        it.fontSize(textSize)
                        it.look(look)
                        it.onLink = { address -> links.open(address, session.hostName) }
                        it.onPasteFiles = { items ->
                            if (session.canControl) {
                                scope.launch { model.runAction { pasteFiles(model, context, session, items) } }
                            }
                        }
                    },
                    modifier = Modifier.fillMaxSize().padding(8.dp)
                )
                KodosiTheme(dark = look == TerminalLook.DARK) {
                    val power = session.hostDeviceId?.let { account.power[it] }
                    val cover = coverOf(session, online, state, openResults[sessionId], power, keptScreen)
                    val leaving =
                        LocalNavAnimatedContentScope.current.transition.targetState == EnterExitState.PostExit
                    val kept = remember(leaving) { cover }
                    val shown = if (leaving) kept else cover
                    CoverLayer(
                        shown as? Cover.Card,
                        connect = connection::retry,
                        reconnect = model.account::retryConnection,
                        wake = {
                            session.hostDeviceId?.let { id -> wakeGate.run { model.account.wakeComputer(id) } }
                        }
                    )
                    ReconnectingNotice(
                        shown == Cover.KeptScreen ||
                            (session.waitsForConnection && state == TerminalConnection.State.Rendered),
                        Modifier.align(Alignment.TopCenter).padding(top = 10.dp)
                    )
                }
            }
            WindowControls(model, session)
            if (composing) {
                val inline = compactIme()
                val controls: @Composable () -> Unit = {
                    ActionIcon(AppSymbol.KEYBOARD, R.string.keyboard, {
                        composing = false
                        view?.showKeyboard()
                    })
                    ActionIcon(AppSymbol.CLOSE, R.string.close, closeComposer)
                }
                MessageComposer(
                    draft,
                    submitting,
                    send = {
                        if (!submitting) {
                            val text = draft.text.toString()
                            submitting = true
                            scope.launch {
                                try {
                                    if (view?.submit(text) == true && draft.text.toString() == text) {
                                        draft.clearText()
                                        if (composing) {
                                            composing = false
                                            focus.clearFocus()
                                            keyboard?.hide()
                                        }
                                    }
                                } finally {
                                    submitting = false
                                }
                            }
                        }
                    },
                    enabled = session.canControl && state == TerminalConnection.State.Rendered,
                    focusRequester = composerFocus,
                    leading = if (inline) controls else null
                )
                if (!inline) {
                    Row(Modifier.fillMaxWidth().navigationBarsPadding(), horizontalArrangement = Arrangement.End) {
                        controls()
                    }
                }
            } else if (typing) {
                KeyRow(view, control, look) {
                    if (landscape) {
                        ActionIcon(AppSymbol.COMPOSE, R.string.compose, { composing = true })
                        ActionIcon(AppSymbol.HIDE_KEYBOARD, R.string.hide_keyboard, { keyboard?.hide() })
                        SessionActions(model, session, view, back, canvas, {
                            renaming = true
                        }, { sharing = true }, { closing = true })
                    }
                }
            } else {
                Row(
                    Modifier.fillMaxWidth().navigationBarsPadding().padding(10.dp),
                    horizontalArrangement = Arrangement.End
                ) {
                    if (session.needsUser && session.agent.isAgent &&
                        state == TerminalConnection.State.Rendered
                    ) {
                        listOf("1", "2", "3").forEach { answer ->
                            KeyCap(answer, look = look) { view?.paste(answer, enter = true) }
                        }
                        Spacer(Modifier.weight(1f))
                    } else if (session.offersContinue) {
                        KodosiButton(
                            stringResource(R.string.continue_task),
                            onClick = {
                                scope.launch { model.runAction { model.sessions.act("session.continue", session) } }
                            },
                            kind = ButtonKind.SECONDARY,
                            size = ButtonSize.SMALL
                        )
                        Spacer(Modifier.weight(1f))
                    }
                    ActionIcon(
                        AppSymbol.COMPOSE,
                        R.string.compose,
                        { composing = true },
                        enabled = session.canControl
                    )
                    ActionIcon(
                        AppSymbol.KEYBOARD,
                        R.string.keyboard,
                        { view?.showKeyboard() },
                        enabled = state == TerminalConnection.State.Rendered
                    )
                }
            }
        }
    }
    clipboardAnswer?.let { answer ->
        fun reply(text: String) {
            clipboardAnswer = null
            if (!answer(text) && text.isNotEmpty()) model.notify(model.words.didNotWork)
        }
        ConfirmDialog(
            session.name,
            stringResource(R.string.clipboard_request),
            stringResource(R.string.approve),
            { reply("") },
            {
                val clipboard = context.getSystemService(android.content.ClipboardManager::class.java)
                reply(clipboard.primaryClip?.takeIf { it.itemCount > 0 }?.getItemAt(0)?.text?.toString().orEmpty())
            }
        )
    }
    if (renaming && session.isOwner) {
        TextEntryDialog(
            stringResource(R.string.rename),
            stringResource(R.string.name),
            session.name,
            dismiss = { renaming = false }
        ) { model.sessions.act("session.rename", session, fields("name" to it.trim())) }
    }
    if (closing) {
        ConfirmDialog(
            stringResource(R.string.close_session),
            stringResource(R.string.close_session_message),
            stringResource(R.string.close_session),
            { closing = false },
            {
                closing = false
                closingChat = chatting
                scope.launch {
                    model.runAction {
                        try {
                            model.sessions.act("session.close", session)
                        } catch (error: Exception) {
                            closingChat = false
                            throw error
                        }
                        back()
                    }
                }
            },
            destructive = true
        )
    }
    if (sharing) {
        SharingSheet(model, session, dismiss = { sharing = false }, addFriend = {
            sharing = false
            addFriend()
        })
    }
}

private suspend fun pasteFiles(model: AppModel, context: Context, session: RuntimeSession, items: List<Uri>) {
    val picture = items.singleOrNull()?.takeIf { AgentPictures.decodes(context, it) }
    if (picture != null) {
        val file = AgentPictures.file(context)
        try {
            AgentPictures.ready(context, picture, file)
            model.sessions.act("session.picture", session, fields("path" to file.absolutePath))
        } finally {
            withContext(NonCancellable + Dispatchers.IO) { file.delete() }
        }
        return
    }
    if (items.size > SentFiles.MOST_PASTED) {
        val most = SentFiles.MOST_PASTED
        throw RuntimeFailure(context.resources.getQuantityString(R.plurals.paste_too_many_files, most, most))
    }
    val files = mutableListOf<File>()
    try {
        for (item in items) files += SentFiles.copy(context, item)
        model.sessions.act("session.files", session, fields("paths" to files.map(File::getAbsolutePath)))
    } finally {
        files.forEach { SentFiles.discard(it) }
    }
}

@Composable
private fun SessionActions(
    model: AppModel,
    session: RuntimeSession,
    view: TerminalView?,
    back: () -> Unit,
    canvas: (String?) -> Unit,
    rename: () -> Unit,
    share: () -> Unit,
    close: () -> Unit,
    find: (() -> Unit)? = null
) {
    val scope = rememberCoroutineScope()
    var menu by remember { mutableStateOf(false) }
    Box {
        ActionIcon(AppSymbol.MENU, R.string.session_actions, { menu = true }, open = menu)
        KodosiMenu(menu, { menu = false }) {
            if (find != null) {
                KodosiMenuItem(text = { Text(stringResource(R.string.chat_find)) }, onClick = {
                    menu = false
                    find()
                })
            }
            if (session.canControl || session.canvas?.browser != null) {
                KodosiMenuItem(text = { Text(stringResource(R.string.wake_browser)) }, onClick = {
                    menu = false
                    canvas("browser")
                })
            }
            KodosiMenuItem(
                text = { Text(stringResource(if (session.isOwner) R.string.share_menu else R.string.sharing)) },
                onClick = {
                    menu = false
                    share()
                }
            )
            if (session.isOwner) {
                KodosiMenuItem(text = { Text(stringResource(R.string.rename)) }, onClick = {
                    menu = false
                    rename()
                })
                KodosiMenuItem(text = {
                    Text(stringResource(R.string.interrupt))
                }, enabled = session.canControl, onClick = {
                    menu = false
                    scope.launch { model.runAction { model.sessions.act("session.interrupt", session) } }
                })
                KodosiMenuItem(text = { Text(stringResource(R.string.close_session)) }, onClick = {
                    menu = false
                    close()
                })
                if (session.hostOffline) {
                    KodosiMenuItem(text = { Text(stringResource(R.string.hide_session)) }, onClick = {
                        menu = false
                        scope.launch {
                            model.runAction {
                                model.sessions.act("session.hide", session)
                                back()
                            }
                        }
                    })
                }
            } else {
                KodosiMenuItem(text = { Text(stringResource(R.string.leave_session)) }, onClick = {
                    menu = false
                    scope.launch {
                        model.runAction {
                            model.sessions.act("session.leave", session)
                            back()
                        }
                    }
                })
            }
            LocalScreenRefresh.current?.let { refresh ->
                KodosiMenuItem(text = { Text(stringResource(R.string.refresh_screen)) }, onClick = {
                    menu = false
                    refresh()
                })
            }
            if (view != null) {
                KodosiMenuItem(text = {
                    Text(stringResource(R.string.paste))
                }, enabled = session.canControl, onClick = {
                    menu = false
                    view.pasteClipboard()
                })
                KodosiMenuItem(text = { Text(stringResource(R.string.select_text)) }, onClick = {
                    menu = false
                    view.selectAll()
                })
            }
        }
    }
}

@Composable
private fun <T : Any> NameSign(value: T?, label: String, content: @Composable (T) -> Unit) {
    val fading = fade<Float>()
    val pop = snappy<Float>()
    AnimatedContent(
        value,
        transitionSpec = {
            (fadeIn(fading) + scaleIn(pop, initialScale = 0.6f)) togetherWith
                (fadeOut(fading) + scaleOut(pop, targetScale = 0.6f)) using SizeTransform(clip = false)
        },
        contentKey = { it != null },
        label = label
    ) { shown ->
        if (shown != null) {
            Row {
                Spacer(Modifier.width(6.dp))
                content(shown)
            }
        }
    }
}

private sealed interface HeaderLine {
    data class Caption(val words: String, val color: Color) : HeaderLine

    data class Place(val host: String, val folder: String?, val system: String?) : HeaderLine
}

@Composable
private fun Header(
    session: RuntimeSession,
    online: Boolean,
    retryConnection: () -> Unit,
    back: () -> Unit,
    rename: () -> Unit,
    showChanges: () -> Unit,
    system: String?
) {
    val colors = KodosiTheme.colors
    Row(
        verticalAlignment = Alignment.CenterVertically,
        modifier = Modifier.fillMaxWidth().padding(end = 4.dp)
    ) {
        ActionIcon(AppSymbol.BACK, R.string.back, back)
        AgentMark(
            session.agent,
            24.dp,
            account = session.programAccount,
            activity = if (session.isWorking) MarkActivity.WORKING else MarkActivity.AWAKE
        )
        Spacer(Modifier.width(8.dp))
        Column(
            Modifier.weight(1f).heightIn(min = 48.dp).clickable(
                interactionSource = remember { MutableInteractionSource() },
                indication = null,
                enabled = session.isOwner,
                role = Role.Button,
                onClickLabel = stringResource(R.string.rename),
                onClick = rename
            ),
            verticalArrangement = Arrangement.Center
        ) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Crossfade(session.name, Modifier.weight(1f, fill = false), fade(), label = "name") { name ->
                    Text(
                        name,
                        style = KodosiType.headline,
                        color = colors.ink,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis
                    )
                }
                NameSign(session.helpers.takeIf { it > 0 }, "helpers") { count ->
                    HelperMarks(session.agent, count, account = session.programAccount)
                }
                NameSign(session.sign(), "sign") { sign -> StatusSign(sign, 13.dp) }
            }
            val line = if (session.unreachable(online)) {
                captionOf(session, online).let { (words, color) -> HeaderLine.Caption(words, color) }
            } else {
                val host = session.hostName ?: stringResource(R.string.remote_computer)
                HeaderLine.Place(
                    if (session.direct) "$host · ${stringResource(R.string.straight_connection)}" else host,
                    session.folderName,
                    system
                )
            }
            Crossfade(line, animationSpec = fade(), label = "line") { shown ->
                when (shown) {
                    is HeaderLine.Caption -> Text(
                        shown.words,
                        style = KodosiType.footnote,
                        color = shown.color,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis
                    )

                    is HeaderLine.Place -> Row(
                        horizontalArrangement = Arrangement.spacedBy(4.dp),
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        AppIcon(computerSymbol(shown.system), Modifier.size(10.dp), tint = colors.inkFaint)
                        Text(
                            shown.host,
                            style = KodosiType.caption,
                            color = colors.inkFaint,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                            modifier = Modifier.weight(1f, fill = false)
                        )
                        shown.folder?.let {
                            AppIcon(AppSymbol.FORWARD, Modifier.size(7.dp), tint = colors.inkFaint)
                            AppIcon(AppSymbol.FOLDER, Modifier.size(10.dp))
                            Text(
                                it,
                                style = KodosiType.caption,
                                color = colors.inkMuted,
                                maxLines = 1,
                                overflow = TextOverflow.MiddleEllipsis,
                                modifier = Modifier.weight(1f, fill = false)
                            )
                        }
                    }
                }
            }
        }
        session.changes?.let { changes -> BranchChangesKey(changes, showChanges) }
        if (session.isConnected && session.unreachable(online)) {
            KodosiButton(stringResource(R.string.try_again), onClick = retryConnection, kind = ButtonKind.GHOST)
        }
    }
}

private sealed interface Cover {
    data object KeptScreen : Cover

    data class Card(val title: String, val message: String?, val working: Boolean, val action: CoverAction?) : Cover
}

private enum class CoverAction { CONNECT, RECONNECT, RETRY, WAKE, WAKING }

@Composable
private fun coverOf(
    session: RuntimeSession,
    online: Boolean,
    state: TerminalConnection.State,
    opened: OpenResult?,
    power: ComputerPower?,
    keptScreen: Boolean
): Cover? {
    val connecting = if (keptScreen) {
        Cover.KeptScreen
    } else {
        Cover.Card(stringResource(R.string.connecting), null, working = true, action = null)
    }
    val unavailable = stringResource(R.string.session_not_available)
    return when {
        !session.isConnected -> when {
            session.connectionState == RuntimeSession.Connection.BLOCKED ->
                Cover.Card(statusLabel(session), session.message, working = false, action = null)

            session.unreachable(online) -> Cover.Card(
                stringResource(R.string.offline),
                stringResource(R.string.session_opens_when_connection_back),
                working = false,
                action = CoverAction.RECONNECT
            )

            session.status == RuntimeSession.Status.OFFLINE -> Cover.Card(
                statusLabel(session),
                power?.problem ?: stringResource(R.string.session_opens_when_back),
                working = power?.waking == true,
                action = when {
                    power?.waking == true -> CoverAction.WAKING
                    power?.canWake == true -> CoverAction.WAKE
                    else -> null
                }
            )

            session.connectionState == RuntimeSession.Connection.OFFLINE &&
                (opened != null || session.message != null || !session.canOpen) -> Cover.Card(
                statusLabel(session),
                opened?.failure ?: session.message,
                working = false,
                action = if (session.canOpen) CoverAction.CONNECT else null
            )

            else -> connecting
        }

        session.unreachable(online) && state !is TerminalConnection.State.Closed -> null

        else -> when (state) {
            TerminalConnection.State.Rendered -> null

            TerminalConnection.State.Connecting -> connecting

            is TerminalConnection.State.Closed ->
                Cover.Card(
                    unavailable,
                    state.reason ?: stringResource(R.string.session_closed),
                    false,
                    CoverAction.RETRY
                )

            is TerminalConnection.State.Failed -> Cover.Card(unavailable, state.message, false, CoverAction.RETRY)
        }
    }
}

@Composable
private fun CoverLayer(cover: Cover.Card?, connect: () -> Unit, reconnect: () -> Unit, wake: () -> Unit) {
    val fading = fade<Float>()
    AnimatedContent(
        cover,
        Modifier.fillMaxSize(),
        transitionSpec = { (fadeIn(fading) togetherWith fadeOut(fading)).using(null) },
        label = "cover"
    ) { shown ->
        if (shown != null) {
            StateCard(shown.title, shown.message, shown.working) {
                when (shown.action) {
                    CoverAction.CONNECT -> KodosiButton(stringResource(R.string.connect), onClick = connect)
                    CoverAction.RECONNECT -> KodosiButton(stringResource(R.string.try_again), onClick = reconnect)
                    CoverAction.RETRY -> KodosiButton(stringResource(R.string.try_again), onClick = connect)
                    CoverAction.WAKE -> KodosiButton(stringResource(R.string.wake_computer), onClick = wake)
                    CoverAction.WAKING -> KodosiButton(stringResource(R.string.waking), onClick = {}, enabled = false)
                    null -> Unit
                }
            }
        }
    }
}

@Composable
private fun StateCard(title: String, message: String?, working: Boolean, action: @Composable () -> Unit) {
    val colors = KodosiTheme.colors
    Column(
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(12.dp, Alignment.CenterVertically),
        modifier = Modifier.fillMaxSize().background(colors.terminal).padding(24.dp)
    ) {
        if (working) {
            ProgressCaption(title)
        } else {
            Text(title, style = KodosiType.headline, color = colors.ink, textAlign = TextAlign.Center)
        }
        if (message != null) {
            Text(
                message,
                style = KodosiType.footnote,
                color = colors.inkMuted,
                textAlign = TextAlign.Center,
                modifier = Modifier.widthIn(max = 320.dp)
            )
        }
        action()
    }
}

@Composable
private fun KeyRow(view: TerminalView?, control: Boolean, look: TerminalLook, actions: @Composable () -> Unit) {
    FlowRow(
        horizontalArrangement = Arrangement.SpaceBetween,
        modifier = Modifier.fillMaxWidth().padding(horizontal = 6.dp, vertical = 4.dp)
    ) {
        KeyCap("esc", stringResource(R.string.key_escape), look = look) { view?.press(TerminalKernel.Key.ESCAPE) }
        KeyCap("tab", stringResource(R.string.key_tab), look = look) { view?.press(TerminalKernel.Key.TAB) }
        KeyCap("ctrl", stringResource(R.string.key_control), on = control, look = look) {
            view?.let { it.control = !it.control }
        }
        Spacer(Modifier.width(2.dp))
        KeyCap("", stringResource(R.string.key_left), symbol = AppSymbol.ARROW_LEFT, look = look) {
            view?.press(TerminalKernel.Key.LEFT)
        }
        KeyCap("", stringResource(R.string.key_up), symbol = AppSymbol.ARROW_UP, look = look) {
            view?.press(TerminalKernel.Key.UP)
        }
        KeyCap("", stringResource(R.string.key_down), symbol = AppSymbol.ARROW_DOWN, look = look) {
            view?.press(TerminalKernel.Key.DOWN)
        }
        KeyCap("", stringResource(R.string.key_right), symbol = AppSymbol.ARROW_RIGHT, look = look) {
            view?.press(TerminalKernel.Key.RIGHT)
        }
        Spacer(Modifier.width(2.dp))
        actions()
    }
}

@Composable
private fun KeyCap(
    cap: String,
    label: String = cap,
    on: Boolean = false,
    symbol: AppSymbol? = null,
    look: TerminalLook,
    press: () -> Unit
) {
    val colors = look.colors
    val shape = RoundedCornerShape(Radius.sm)
    val interaction = remember { MutableInteractionSource() }
    val pressed by interaction.collectIsPressedAsState()
    val focused by interaction.collectIsFocusedAsState()
    val fill = when {
        on && colors.paper -> colors.ink
        on -> colors.accentSoft
        else -> colors.lifted
    }
    val ink = when {
        on && colors.paper -> colors.raised
        on -> colors.accentStrong
        else -> colors.inkMuted
    }
    Box(
        contentAlignment = Alignment.Center,
        modifier = Modifier
            .defaultMinSize(minWidth = 48.dp, minHeight = 48.dp)
            .clickable(interaction, indication = null, role = Role.Button, onClick = press)
            .semantics {
                contentDescription = label
                if (on) selected = true
            }
            .padding(horizontal = 4.dp, vertical = 3.dp)
    ) {
        Box(
            Modifier.defaultMinSize(minWidth = 32.dp, minHeight = 42.dp)
                .bezel(colors, shape, if (pressed) lerp(fill, Color.Black, 0.08f) else fill, quiet = true)
                .border(1.5.dp, if (focused) colors.accentStrong else Color.Transparent, shape)
                .padding(horizontal = 8.dp),
            contentAlignment = Alignment.Center
        ) {
            if (symbol == null) {
                Text(
                    cap,
                    style = KodosiType.footnote.copy(fontFamily = FontFamily.Monospace, fontSize = 12.5.sp),
                    color = ink,
                    maxLines = 1,
                    softWrap = false
                )
            } else {
                AppIcon(symbol, Modifier.size(12.dp), tint = ink)
            }
        }
    }
}

@Composable
private fun FaceSwitch(chatting: Boolean, choose: (Boolean) -> Unit) {
    SegmentedPill(
        listOf(
            SegmentOption(stringResource(R.string.terminal), AppSymbol.TERMINAL),
            SegmentOption(stringResource(R.string.chat), AppSymbol.CHAT)
        ),
        if (chatting) 1 else 0,
        symbolic = true
    ) { choose(it == 1) }
}

@Composable
private fun BranchChangesKey(changes: BranchChanges, show: () -> Unit) {
    val description = stringResource(R.string.branch_changes, changes.added, changes.removed)
    Box(
        contentAlignment = Alignment.Center,
        modifier = Modifier
            .defaultMinSize(minHeight = 48.dp)
            .clickable(role = Role.Button, onClickLabel = stringResource(R.string.show_changes), onClick = show)
            .semantics { contentDescription = description }
            .padding(horizontal = 8.dp)
    ) {
        Text(
            "+${changes.added} \u2212${changes.removed}",
            style = KodosiType.caption,
            color = KodosiTheme.colors.inkMuted,
            maxLines = 1
        )
    }
}
