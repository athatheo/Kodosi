package com.kodosi.mobile.chat

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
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
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.sessions.AgentKind
import com.kodosi.mobile.sessions.AgentSettingsSection
import com.kodosi.mobile.sessions.RuntimeSession
import com.kodosi.mobile.sessions.SessionFace
import com.kodosi.mobile.sessions.changesAgent
import com.kodosi.mobile.sessions.rememberAgentModels
import com.kodosi.mobile.ui.LinkOpener
import com.kodosi.mobile.ui.LocalLinkOpener
import kotlinx.coroutines.launch

/**
 * A session's chat, shown in place of its terminal on the app's surface. The chat's pipe stays open
 * while the chat is visible, links in it follow the rules of the session's computer, and its rows
 * keep the name of the agent that wrote them after that agent ends. A session that a message names
 * opens with [openSession]. A link to what the session's canvas shows opens there with [openCanvas],
 * and so does the name of a file that the canvas shows.
 */
@Composable
fun SessionChatView(
    model: AppModel,
    session: RuntimeSession,
    openSession: (String) -> Unit,
    openCanvas: (String) -> Unit,
    modifier: Modifier = Modifier
) {
    val chat = remember(session.id) { model.canvas.chat(session.id) }
    val view by chat.view.collectAsStateWithLifecycle()
    val account by model.account.state.collectAsStateWithLifecycle()
    val catalog by model.sessions.state.collectAsStateWithLifecycle()
    val opening by rememberUpdatedState(openSession)
    val peerTerminals = view.peers.filter { peer -> catalog.sessions.any { it.id == peer.terminal } }
        .distinctBy { it.name }.associate { it.name to it.terminal }
    val terminals = remember(peerTerminals) { MentionSessions(peerTerminals) { opening(it) } }
    val scope = rememberCoroutineScope()
    LifecycleResumeEffect(chat) {
        val watching = scope.launch { chat.watch() }
        onPauseOrDispose { watching.cancel() }
    }
    val draft = rememberSaveable(session.id, saver = TextFieldState.Saver) { TextFieldState(chat.draft) }
    var unsentMessage by rememberSaveable(session.id) { mutableStateOf(chat.attempt.value?.saved()) }
    LaunchedEffect(draft) {
        chat.resume(draft.text.toString(), unsentMessage?.let { SessionChat.Attempt.of(it) })
        launch { chat.attempt.collect { unsentMessage = it?.saved() } }
        snapshotFlow { draft.text.toString() }.collect { chat.draft = it }
    }
    var sent by rememberSaveable(session.id) { mutableIntStateOf(0) }
    val haptics = LocalHapticFeedback.current
    val keyboard = LocalSoftwareKeyboardController.current
    val focus = LocalFocusManager.current
    val hideKeyboard: () -> Unit = {
        focus.clearFocus()
        keyboard?.hide()
    }
    var viewing by remember(session.id) { mutableStateOf<String?>(null) }
    val pictureSource = remember(chat) {
        ChatPictureSource(chat) { picture ->
            hideKeyboard()
            viewing = picture.name
        }
    }
    val ask = view.asks.firstOrNull()?.id
    var seen by remember { mutableStateOf(ask) }
    LaunchedEffect(ask) {
        // Dismiss the keyboard on a new prompt so the ask card has enough vertical space.
        if (ask != null && ask != seen) {
            haptics.performHapticFeedback(HapticFeedbackType.LongPress)
            if (draft.text.isBlank()) hideKeyboard()
        }
        seen = ask
    }
    val agentModels = rememberAgentModels(model, session, load = session.agent.isAgent)
    val known = KnownModels(
        label = { id -> ChatWords.modelName(id, agentModels.models) },
        levels = agentModels::levels
    )
    val links = LocalLinkOpener.current
    val canvas by rememberUpdatedState(session.canvas)
    val showing by rememberUpdatedState(openCanvas)
    val opener = remember(links, session.hostName) {
        LinkOpener { address, _ ->
            val shown = canvas?.shownAt(address)
            if (shown != null) showing(shown) else links.open(address, session.hostName)
        }
    }
    val shownFiles = remember(session.canvas?.items) { session.canvas?.items.orEmpty().map { it.key } }
    // The words [typed] in the composer leave it only once the runtime has the message.
    val submit: (text: String, typed: String, lost: () -> Unit) -> Boolean = { text, typed, lost ->
        chat.submit(text, scope) { taken ->
            if (taken) {
                draft.leave(typed)
                sent++
                haptics.performHapticFeedback(HapticFeedbackType.Confirm)
            } else {
                lost()
            }
        }
    }
    // Talking goes on from the words that the person typed, which go out with its first message; spoken words
    // that did not go wait in the composer.
    val talkSubmit: (String) -> Boolean = { message ->
        val typed = draft.text.toString()
        submit(joinedWords(typed.trim(), message), typed) {
            draft.setTextAndPlaceCursorAtEnd(joinedWords(draft.text.toString().trimEnd(), message))
        }
    }
    val talk = rememberChatTalk(chat, session, view, talkSubmit) { words ->
        draft.setTextAndPlaceCursorAtEnd(joinedWords(draft.text.toString().trimEnd(), words))
        // Talk mode also ends as the chat view leaves, when the draft no longer follows its field.
        chat.draft = draft.text.toString()
    }
    CompositionLocalProvider(
        LocalLinkOpener provides opener,
        LocalProseFolder provides view.facts.folder,
        LocalProseShown provides shownFiles,
        LocalChatPictures provides pictureSource
    ) {
        Box(modifier.semantics { testTagsAsResourceId = true }, contentAlignment = Alignment.TopCenter) {
            Column(Modifier.widthIn(max = 760.dp).fillMaxSize()) {
                val writer = AgentKind.of(view.facts.agent).takeIf { it.isAgent } ?: session.agent
                ChatThread(
                    view,
                    writer,
                    account.userId,
                    sent,
                    terminals,
                    hideKeyboard,
                    Modifier.weight(1f).fillMaxWidth()
                )
                ChatDock(
                    chat,
                    view,
                    session.agent,
                    draft,
                    talk,
                    known,
                    send = {
                        val typed = draft.text.toString()
                        submit(typed, typed) {}
                    },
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

/** Takes the words that went out of the draft, and keeps the words that the person typed after them. */
private fun TextFieldState.leave(sent: String) {
    val now = text.toString()
    if (now.startsWith(sent)) setTextAndPlaceCursorAtEnd(now.removePrefix(sent).trimStart())
}
