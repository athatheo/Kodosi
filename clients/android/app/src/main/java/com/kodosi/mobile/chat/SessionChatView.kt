package com.kodosi.mobile.chat

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.material3.adaptive.currentWindowAdaptiveInfoV2
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.testTagsAsResourceId
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.window.core.layout.WindowSizeClass
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.canvas.WindowControls
import com.kodosi.mobile.sessions.AgentKind
import com.kodosi.mobile.sessions.AgentSettingsSection
import com.kodosi.mobile.sessions.RuntimeSession
import com.kodosi.mobile.sessions.SessionFace
import com.kodosi.mobile.sessions.changesAgent
import com.kodosi.mobile.sessions.rememberAgentModels
import com.kodosi.mobile.ui.LinkOpener
import com.kodosi.mobile.ui.LocalLinkOpener
import com.kodosi.mobile.ui.compactIme
import kotlinx.coroutines.launch

@Composable
fun SessionChatView(
    model: AppModel,
    session: RuntimeSession,
    openSession: (String) -> Unit,
    openCanvas: (String) -> Unit,
    finding: Boolean,
    closeFind: () -> Unit,
    modifier: Modifier = Modifier
) {
    val chat = remember(session.id) { model.canvas.chat(session.id) }
    val view by chat.view.collectAsStateWithLifecycle()
    val account by model.account.state.collectAsStateWithLifecycle()
    val catalog by model.sessions.state.collectAsStateWithLifecycle()
    val opening by rememberUpdatedState(openSession)
    val peerTerminals = remember(view.peers, catalog.sessions) {
        view.peers.filter { peer -> catalog.sessions.any { it.id == peer.terminal } }
            .distinctBy { it.name }.associate { it.name to it.terminal }
    }
    val terminals = remember(peerTerminals) { MentionSessions(peerTerminals) { opening(it) } }
    val scope = rememberCoroutineScope()
    LifecycleResumeEffect(chat) {
        val watching = scope.launch { chat.watch() }
        onPauseOrDispose { watching.cancel() }
    }
    val draft = chat.draft
    var unsentMessage by rememberSaveable(session.id) { mutableStateOf(chat.attempt.value?.saved()) }
    var savedMissingFiles by rememberSaveable(session.id) { mutableStateOf(chat.missingFiles) }
    LaunchedEffect(chat) {
        chat.restore(unsentMessage?.let { SessionChat.Attempt.of(it) }, savedMissingFiles)
        launch { snapshotFlow { draft.text.toString() }.collect(chat::draftChanged) }
        launch { snapshotFlow { chat.missingFiles }.collect { savedMissingFiles = it } }
        chat.attempt.collect { unsentMessage = it?.saved() }
    }
    val haptics = LocalHapticFeedback.current
    val keyboard = LocalSoftwareKeyboardController.current
    val focus = LocalFocusManager.current
    val hideKeyboard: () -> Unit = {
        focus.clearFocus()
        keyboard?.hide()
    }
    val target = view.target
    val destination = target?.destination
    var previous by rememberSaveable { mutableStateOf(destination) }
    val switched = destination != null && previous != null && previous != destination
    LaunchedEffect(destination) {
        if (switched && finding) closeFind()
        if (destination != null) previous = destination
    }
    var sent by remember(chat, destination) { mutableIntStateOf(0) }
    var viewing by remember(chat, destination) { mutableStateOf<String?>(null) }
    val pictureSource = remember(chat, destination) {
        ChatPictureSource(chat) { picture ->
            hideKeyboard()
            viewing = picture.name
        }
    }
    val ask = view.displayedQuestion?.id
    var seen by remember { mutableStateOf(ask) }
    LaunchedEffect(ask) {
        if (ask != null && ask != seen) {
            haptics.performHapticFeedback(HapticFeedbackType.LongPress)
            if (draft.text.isBlank()) hideKeyboard()
        }
        seen = ask
    }
    val agentModels = rememberAgentModels(model, session, load = session.agent.isAgent)
    val known = remember(agentModels) {
        KnownModels(
            label = { id -> ChatWords.modelName(id, agentModels.models) },
            levels = agentModels::levels
        )
    }
    val links = LocalLinkOpener.current
    val canvas by rememberUpdatedState(session.canvas)
    val showing by rememberUpdatedState(openCanvas)
    val opener = remember(links, session.hostName) {
        LinkOpener { address, _ ->
            val shown = canvas?.shownAt(address)
            if (shown != null) showing(shown) else links.open(address, session.hostName)
        }
    }
    val shownFiles = remember(session.canvas?.items) {
        session.canvas?.items.orEmpty().filter { it.available }.map { it.key }
    }
    val compact = !currentWindowAdaptiveInfoV2()
        .windowSizeClass
        .isWidthAtLeastBreakpoint(WindowSizeClass.WIDTH_DP_MEDIUM_LOWER_BOUND)
    LifecycleResumeEffect(chat, destination, compact) {
        val feedback = scope.launch {
            chat.submitted.collect { sentTo ->
                if (sentTo == destination && chat.view.value.chat?.destination == sentTo) {
                    sent++
                    haptics.performHapticFeedback(HapticFeedbackType.Confirm)
                    if (compact && draft.text.isEmpty()) hideKeyboard()
                }
            }
        }
        onPauseOrDispose { feedback.cancel() }
    }
    val talk = rememberChatTalk(chat, session, view)
    CompositionLocalProvider(
        LocalLinkOpener provides opener,
        LocalProseFolder provides view.facts.folder,
        LocalProseShown provides shownFiles,
        LocalDraftActions provides remember(chat, destination, talk) {
            destination?.let { chat.messageActions(it) { talk.on } }
        }.takeIf { view.canWrite && view.asks.isEmpty() && !talk.on },
        LocalChatPictures provides pictureSource,
        LocalChatWritings provides remember(chat) { { id: String -> chat.writing(id) } }
    ) {
        Box(modifier.semantics { testTagsAsResourceId = true }, contentAlignment = Alignment.TopCenter) {
            Column(Modifier.widthIn(max = 760.dp).fillMaxSize()) {
                val writer = AgentKind.of(view.facts.agent).takeIf { it.isAgent } ?: session.agent
                key(destination) {
                    ChatThread(
                        view,
                        writer,
                        account.userId,
                        sent,
                        terminals,
                        hideKeyboard,
                        openFile = { key ->
                            val current = model.sessions.state.value.sessions.firstOrNull {
                                it.id == session.id && it.incarnationId == session.incarnationId
                            }
                            if (current?.canvas?.availableFile(key) != null) {
                                openCanvas(key)
                            }
                        },
                        finding = finding && !switched,
                        closeFind = {
                            hideKeyboard()
                            closeFind()
                        },
                        modifier = Modifier.weight(1f).fillMaxWidth()
                    )
                }
                WindowControls(model, session, microphoneBusy = talk.on)
                if (finding && compactIme() && !talk.on) {
                    if (chat.focusDraft) LaunchedEffect(Unit) { closeFind() }
                    return@Column
                }
                ChatDock(
                    chat,
                    view,
                    session.agent,
                    draft,
                    talk,
                    known,
                    send = { chat.submit(target) },
                    handOff = { peer ->
                        chat.handOff(peer).also { handed ->
                            if (handed) {
                                sent++
                                haptics.performHapticFeedback(HapticFeedbackType.Confirm)
                            }
                        }
                    },
                    showTerminal = {
                        hideKeyboard()
                        model.sessions.pick(SessionFace.TERMINAL, session.id)
                    },
                    changesAgent = session.changesAgent(),
                    goOn = if (session.offersContinue) {
                        { scope.launch { model.runAction { model.sessions.act("session.continue", session) } } }
                    } else {
                        null
                    }
                ) { AgentSettingsSection(model, session) }
            }
        }
    }
    viewing?.let { start ->
        val viewed = remember(view.items, view.queued) { viewedPictures(view.items, view.queued) }
        key(start) { PictureViewer(chat, viewed, start) { viewing = null } }
    }
}

internal fun SessionChat.messageActions(destination: String, talking: () -> Boolean) = DraftActions(draft) { words ->
    val current = view.value
    if (current.canWrite && current.asks.isEmpty() && current.chat?.destination == destination &&
        !talking()
    ) {
        write(words)
    }
}

internal class DraftActions(private val draft: TextFieldState, private val write: (String) -> Unit) {
    val empty: Boolean get() = draft.text.isEmpty()

    fun quote(words: String) {
        val quote = words.lineSequence().joinToString("\n") { "> $it" }
        write((if (empty) "" else "\n\n") + quote + "\n\n")
    }

    fun reuse(words: String) {
        if (empty) write(words)
    }
}

internal val LocalDraftActions = compositionLocalOf<DraftActions?> { null }

internal val LocalChatWritings = staticCompositionLocalOf<(String) -> ChatWriting?> { { null } }
