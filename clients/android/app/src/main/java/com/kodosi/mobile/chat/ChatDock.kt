package com.kodosi.mobile.chat

import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.SizeTransform
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.wrapContentHeight
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.clearText
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.layout.SubcomposeLayout
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Popup
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.kodosi.mobile.R
import com.kodosi.mobile.sessions.AgentKind
import com.kodosi.mobile.sessions.StatusForm
import com.kodosi.mobile.sessions.agentLabel
import com.kodosi.mobile.ui.ActionIcon
import com.kodosi.mobile.ui.AgentMark
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.ButtonKind
import com.kodosi.mobile.ui.ButtonSize
import com.kodosi.mobile.ui.Elevation
import com.kodosi.mobile.ui.KodosiButton
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.MarkActivity
import com.kodosi.mobile.ui.MessageComposer
import com.kodosi.mobile.ui.Radius
import com.kodosi.mobile.ui.StatusSign
import com.kodosi.mobile.ui.Unfolding
import com.kodosi.mobile.ui.compactIme
import com.kodosi.mobile.ui.fade
import com.kodosi.mobile.ui.raised
import com.kodosi.mobile.ui.reducedMotion
import com.kodosi.mobile.ui.snappy
import kotlinx.coroutines.delay

internal class KnownModels(val label: (String) -> String, val levels: (String?) -> List<String>)

private val ChatFacts.hasUsage: Boolean
    get() = context != null || limits.isNotEmpty() || (cost ?: 0.0) > 0 || credits != null

@Composable
internal fun ChatDock(
    chat: SessionChat,
    view: ChatView,
    agent: AgentKind,
    draft: TextFieldState,
    talk: ChatTalk,
    models: KnownModels,
    send: () -> Boolean,
    handOff: (ChatPeer) -> Boolean,
    showTerminal: () -> Unit,
    changesAgent: Boolean,
    goOn: (() -> Unit)?,
    agentMenu: @Composable () -> Unit
) {
    val colors = KodosiTheme.colors
    val tasks = view.tasks.takeIf { list -> list.any { it.state != TaskState.DONE } }.orEmpty()
    val leaving = remember { mutableStateOf(tasks) }
    SideEffect { if (tasks.isNotEmpty()) leaving.value = tasks }
    val helpers = view.helpers
    val leavingHelpers = remember { mutableStateOf(helpers) }
    SideEffect { if (helpers.isNotEmpty()) leavingHelpers.value = helpers }
    var modelOpen by remember { mutableStateOf(false) }
    var usageOpen by remember { mutableStateOf(false) }
    var settingsOpen by remember { mutableStateOf(false) }
    val offersSettings = view.commands.any { it.opens == ChatControl.SETTINGS }
    val focus = LocalFocusManager.current
    val keyboard = LocalSoftwareKeyboardController.current
    fun canOpen(control: ChatControl): Boolean {
        if (!view.canCompose || view.question != null || chat.literalDraft ||
            chat.attachments.items.isNotEmpty() ||
            chat.attachments.preparing > 0 || chat.missingFiles.isNotEmpty()
        ) {
            return false
        }
        return when (control) {
            ChatControl.MODEL -> changesAgent && view.facts.model != null
            ChatControl.USAGE -> view.facts.hasUsage
            ChatControl.SETTINGS -> offersSettings
        }
    }
    val open: (ChatControl) -> Unit = { control ->
        focus.clearFocus()
        keyboard?.hide()
        when (control) {
            ChatControl.MODEL -> modelOpen = changesAgent
            ChatControl.USAGE -> usageOpen = true
            ChatControl.SETTINGS -> settingsOpen = offersSettings
        }
    }
    val choose: (ChatCommand) -> Unit = choose@{ command ->
        if (!view.canCompose || view.question != null || chat.literalDraft || command !in view.commands) return@choose
        val control = command.opens
        if (control != null && canOpen(control)) {
            draft.clearText()
            open(control)
        } else {
            draft.setTextAndPlaceCursorAtEnd("/${command.name} ")
        }
    }
    val suggestions by remember(draft, view.commands, view.question) {
        derivedStateOf {
            if (view.question == null && !chat.literalDraft) {
                ChatCommandMatch.commands(view.commands, draft.text)
            } else {
                emptyList()
            }
        }
    }
    val shownSuggestions = remember { mutableStateOf(suggestions) }
    SideEffect { if (suggestions.isNotEmpty()) shownSuggestions.value = suggestions }
    var handedOff by remember { mutableStateOf<String?>(null) }
    val query by remember(draft, view.commands, view.question) {
        derivedStateOf {
            val text = draft.text
            val caret = draft.selection.end
            val sameAsHandedOff = handedOff != null && handedOff == text.toString()
            if (draft.selection.collapsed && suggestions.isEmpty() && !sameAsHandedOff) {
                ChatMentionMatch.query(text, caret)
            } else {
                null
            }
        }
    }
    val namedPeers = query?.let { ChatMentionMatch.peers(view.peers, it) }.orEmpty()
    val shownPeers = remember { mutableStateOf(namedPeers) }
    SideEffect { if (namedPeers.isNotEmpty()) shownPeers.value = namedPeers }
    val mentionPeer: (ChatPeer) -> Unit = { peer ->
        ChatMentionMatch.complete(draft, peer)
    }
    val handOffPeer: (ChatPeer) -> Unit = { peer ->
        if (query != null && handOff(peer)) {
            ChatMentionMatch.complete(draft, null)
            handedOff = draft.text.toString()
        }
    }
    val composer = remember { FocusRequester() }
    val type = { chat.focusDraft = true }
    LaunchedEffect(chat.focusDraft, talk) {
        if (chat.focusDraft) talk.end()
    }
    val startTalk = rememberTalkStart({ talk.permitted }, { talk.note = TalkNote.MICROPHONE }, talk::start)
    val attachments = rememberDockAttachments(chat.attachments, chat.scope)
    val refused = stringResource(R.string.did_not_work)
    val sendDraft = {
        val control = view.control(draft.text.toString())
        if (control != null && canOpen(control)) {
            draft.clearText()
            open(control)
        } else {
            attachments.refusal = if (send()) null else refused
        }
    }
    val attachedSend = (attachments.attached.isNotEmpty() || attachments.preparing > 0) && view.question == null
    val sending by chat.sending.collectAsStateWithLifecycle()
    val unsent by chat.unsent.collectAsStateWithLifecycle()
    val missing = chat.missingFiles
    val ready = missing.isEmpty() && (attachments.preparing == 0 || view.question != null)
    val away = view.linked && view.state == ChatState.AWAY
    val compact = compactIme()
    val ask = view.displayedQuestion
    val fading = fade<Float>()
    val exitFade = if (reducedMotion()) snap<Float>() else tween(120)
    val rising = snappy<IntOffset>()
    val sizing = snappy<IntSize>()
    val drop = with(LocalDensity.current) { 8.dp.roundToPx() }
    DockLayout(
        asking = ask != null,
        above = {
            key(chat) {
                val waiting = view.queued.filterNot { it.starting }
                val list = rememberLazyListState(initialFirstVisibleItemIndex = waiting.size)
                val following = !list.canScrollForward && !list.isScrollInProgress
                LaunchedEffect(waiting.lastOrNull()?.id) {
                    if (following && waiting.isNotEmpty()) list.requestScrollToItem(waiting.size)
                }
                LazyColumn(Modifier.fillMaxWidth(), state = list) {
                    item(key = "activity") {
                        Unfolding(tasks.isNotEmpty()) {
                            ChatTasks(
                                tasks.ifEmpty { leaving.value },
                                Modifier.padding(horizontal = 10.dp, vertical = 4.dp)
                            )
                        }
                        Unfolding(helpers.isNotEmpty()) {
                            ChatHelpers(
                                helpers.ifEmpty { leavingHelpers.value },
                                agent,
                                Modifier.padding(horizontal = 10.dp, vertical = 4.dp)
                            )
                        }
                    }
                    items(waiting, key = { it.id }) { queued -> Queued(chat, queued, agent, showTerminal) }
                }
            }
        },
        card = {
            AnimatedContent(
                ask,
                transitionSpec = {
                    (fadeIn(fading) + slideInVertically(rising) { it / 3 }) togetherWith
                        (fadeOut(exitFade) + slideOutVertically(rising) { drop }) using
                        SizeTransform(clip = false) { _, _ -> sizing }
                },
                contentKey = { it?.id },
                label = "question"
            ) { shown ->
                if (shown != null) {
                    Box(Modifier.padding(horizontal = 10.dp, vertical = 4.dp)) {
                        ChatAskCard(chat, view, shown, agent, showTerminal)
                    }
                } else if (goOn != null && !view.working) {
                    KodosiButton(
                        stringResource(R.string.continue_task),
                        onClick = goOn,
                        modifier = Modifier.padding(horizontal = 10.dp, vertical = 4.dp),
                        kind = ButtonKind.SECONDARY,
                        size = ButtonSize.SMALL
                    )
                }
            }
        },
        notices = {
            if (missing.isNotEmpty()) {
                Row(
                    Modifier.padding(horizontal = 16.dp),
                    verticalAlignment = Alignment.Top
                ) {
                    Text(
                        stringResource(R.string.chat_attach_again, missing.joinToString()),
                        Modifier.weight(1f).heightIn(min = 48.dp).wrapContentHeight(),
                        style = KodosiType.footnote,
                        color = colors.inkMuted
                    )
                    Text(
                        stringResource(R.string.remove),
                        Modifier.heightIn(min = 48.dp).clickable(role = Role.Button, onClick = chat::removeMissingFiles)
                            .padding(horizontal = 8.dp).wrapContentHeight(),
                        style = KodosiType.footnote,
                        color = colors.ink
                    )
                }
            }
            val unconfirmed = if (ask != null && ask.id in view.unconfirmed) {
                stringResource(if (view.linked) R.string.chat_answer_unconfirmed else R.string.reconnecting)
            } else {
                null
            }
            Unfolding(view.failure ?: unconfirmed ?: attachments.refusal ?: unsent) { failure ->
                Row(
                    Modifier.padding(horizontal = 16.dp, vertical = 4.dp),
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    StatusSign(StatusForm.FAILED, 11.dp)
                    Spacer(Modifier.width(7.dp))
                    Text(
                        failure,
                        Modifier.weight(1f),
                        style = KodosiType.footnote,
                        color = colors.inkMuted,
                        maxLines = 3
                    )
                    if (view.canReopen) {
                        Text(
                            stringResource(R.string.try_again),
                            Modifier.heightIn(min = 44.dp).clickable(role = Role.Button, onClick = chat::reopen)
                                .padding(horizontal = 8.dp).wrapContentHeight(),
                            style = KodosiType.footnote,
                            color = colors.ink
                        )
                    }
                }
            }
            if (!away) {
                Unfolding(suggestions.isNotEmpty()) {
                    ChatCommandList(
                        suggestions.ifEmpty { shownSuggestions.value },
                        choose,
                        Modifier.padding(start = 10.dp, end = 10.dp, top = 4.dp)
                    )
                }
                Unfolding(namedPeers.isNotEmpty()) {
                    ChatPeerList(
                        namedPeers.ifEmpty { shownPeers.value },
                        mentionPeer,
                        Modifier.padding(start = 10.dp, end = 10.dp, top = 4.dp),
                        handOff = handOffPeer
                    )
                }
                TalkNoteLine(talk.note, startTalk) { talk.note = null }
                TalkBubble(talk, if (talk.on) draft.text.toString() else "", type)
                if (compact && !talk.on) attachments.Preview()
            }
        },
        below = {
            if (away) {
                Text(
                    stringResource(R.string.chat_no_agent),
                    style = KodosiType.footnote,
                    color = colors.inkFaint,
                    textAlign = TextAlign.Center,
                    modifier = Modifier.fillMaxWidth().navigationBarsPadding().padding(vertical = 14.dp)
                )
            } else {
                AnimatedContent(
                    talk.on,
                    Modifier.navigationBarsPadding(),
                    transitionSpec = {
                        fadeIn(fading) togetherWith fadeOut(fading) using SizeTransform(clip = false) { _, _ -> sizing }
                    },
                    label = "talk bar"
                ) { talking ->
                    if (talking) {
                        TalkBar(
                            talk,
                            asking = view.question != null,
                            canWrite = view.canCompose && missing.isEmpty(),
                            typed = draft.text.isNotBlank() || attachedSend,
                            stop = talk::end,
                            sendTyped = sendDraft
                        )
                    } else {
                        MessageComposer(
                            draft,
                            busy = sending,
                            send = sendDraft,
                            enabled = view.canCompose,
                            focusRequester = composer,
                            placeholder = if (view.question?.body == AskBody.Terminal) {
                                ""
                            } else if (view.question != null) {
                                stringResource(R.string.chat_say_instead)
                            } else {
                                stringResource(R.string.chat_message_agent, agentLabel(agent))
                            },
                            stop = if (view.working) chat::stop else null,
                            talk = {
                                focus.clearFocus()
                                keyboard?.hide()
                                startTalk()
                            }.takeIf { talk.recognizes && missing.isEmpty() },
                            attachments = attachments.composer(
                                view.canCompose && !sending,
                                attachedSend,
                                ready,
                                showPreview = !compact
                            ),
                            facts = {
                                ChatFactKeys(
                                    view.facts,
                                    models,
                                    changesAgent,
                                    FactsMenus(modelOpen, { modelOpen = it }, usageOpen, { usageOpen = it }, agentMenu),
                                    if (offersSettings) ({ settingsOpen = true }) else null
                                )
                            }
                        )
                        // The field takes the focus once it can, as when the chat links again.
                        if (chat.focusDraft && view.canCompose) {
                            LaunchedEffect(Unit) {
                                composer.requestFocus()
                                keyboard?.show()
                                chat.focusDraft = false
                            }
                        }
                    }
                }
                if (settingsOpen) ChatSettingsSheet(chat, view.settings) { settingsOpen = false }
            }
        }
    )
}

@Composable
private fun DockLayout(
    asking: Boolean,
    above: @Composable () -> Unit,
    card: @Composable () -> Unit,
    notices: @Composable () -> Unit,
    below: @Composable () -> Unit
) {
    val details: @Composable () -> Unit = {
        Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState())) { notices() }
    }
    Layout(contents = listOf(above, card, details, below)) { (tops, cards, messages, bottoms), constraints ->
        val free = Constraints(maxWidth = constraints.maxWidth, maxHeight = constraints.maxHeight)
        val bottom = bottoms.map { it.measure(free) }
        val space = (constraints.maxHeight - bottom.sumOf { it.height }).coerceAtLeast(0)
        val noticeRoom = (space - ThreadKeeps.roundToPx()).coerceAtLeast(48.dp.roundToPx()).coerceAtMost(space)
        val notice = messages.single().measure(free.copy(maxHeight = noticeRoom))
        val available = space - notice.height
        val activity = (available * if (asking) 0.22f else 0.4f).toInt()
            .coerceIn(48.dp.roundToPx(), 220.dp.roundToPx()).coerceAtMost(available)
        val top = tops.map { it.measure(free.copy(maxHeight = activity)) }
        val remaining = available - top.sumOf { it.height }
        val room = if (constraints.hasBoundedHeight) {
            (remaining - ThreadKeeps.roundToPx()).coerceAtLeast(CardKeeps.roundToPx()).coerceAtMost(remaining)
        } else {
            Constraints.Infinity
        }
        val middle = cards.map { it.measure(free.copy(maxHeight = room)) }
        val placed = top + middle + notice + bottom
        layout(constraints.maxWidth, placed.sumOf { it.height }) {
            var y = 0
            placed.forEach {
                it.placeRelative(0, y)
                y += it.height
            }
        }
    }
}

private val ThreadKeeps = 72.dp
private val CardKeeps = 140.dp

@Composable
private fun Queued(chat: SessionChat, queued: ChatQueued, agent: AgentKind, showTerminal: () -> Unit) {
    val colors = KodosiTheme.colors
    Column(
        Modifier.fillMaxWidth().padding(start = 48.dp, end = 14.dp),
        horizontalAlignment = Alignment.End
    ) {
        Row(Modifier.heightIn(min = 48.dp), verticalAlignment = Alignment.CenterVertically) {
            if (queued.given == null) {
                ActionIcon(AppSymbol.CLOSE, R.string.remove, { chat.unqueue(queued) }, face = 24.dp)
            }
            MessageActions(
                queued.text,
                hold = {},
                Modifier.weight(1f, fill = false).widthIn(max = 640.dp).raised(colors, MineShape, fill = colors.lifted)
            ) {
                Box(Modifier.padding(horizontal = 12.dp, vertical = 8.dp)) {
                    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                        Row(
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(6.dp)
                        ) {
                            QueuedSign(queued, agent)
                            val handoff = queued.handoff
                            if (handoff != null || queued.text.isNotEmpty()) {
                                Text(
                                    handoff?.let { handOffWords(it.name) } ?: AnnotatedString(queued.text),
                                    style = KodosiType.footnote,
                                    color = colors.ink,
                                    maxLines = 3,
                                    overflow = TextOverflow.Ellipsis,
                                    modifier = Modifier.weight(1f, fill = false)
                                )
                            }
                            if (queued.pictures.isNotEmpty()) QueuedPictures(queued.pictures, colors.lifted)
                        }
                        if (queued.files.isNotEmpty()) FileTiles(queued.files, colors.lifted)
                    }
                }
            }
        }
        if (!queued.terminal && queued.refused != null) {
            Text(
                queued.refused,
                style = KodosiType.caption,
                color = colors.caution,
                textAlign = TextAlign.End,
                modifier = Modifier.widthIn(max = 640.dp).padding(bottom = 4.dp).clearAndSetSemantics {}
            )
        }
        if (queued.terminal) {
            NeedsTerminalView(
                Modifier.heightIn(min = 32.dp).clickable(role = Role.Button, onClick = showTerminal).wrapContentHeight()
            )
        }
    }
}

@Composable
private fun QueuedSign(queued: ChatQueued, agent: AgentKind) {
    val colors = KodosiTheme.colors
    val refusal = queued.refused
    when {
        queued.terminal -> AppIcon(
            AppSymbol.TERMINAL,
            Modifier.size(12.dp),
            description = stringResource(R.string.chat_needs_terminal_view),
            tint = colors.inkFaint
        )

        refusal != null -> StatusSign(
            StatusForm.FAILED,
            9.dp,
            Modifier.clearAndSetSemantics { contentDescription = refusal }
        )

        else -> AppIcon(
            if (queued.given != null) AppSymbol.CHECK else AppSymbol.CLOCK,
            Modifier.size(12.dp),
            description = when (queued.given) {
                ChatGiven.STEP -> stringResource(R.string.chat_reads_before_next_step, agentLabel(agent))
                ChatGiven.TURN -> stringResource(R.string.chat_reads_after_turn, agentLabel(agent))
                null -> stringResource(R.string.chat_waiting_for, agentLabel(agent))
            },
            tint = colors.inkFaint
        )
    }
}

@Composable
private fun ChatTasks(tasks: List<ChatTask>, modifier: Modifier = Modifier) {
    val colors = KodosiTheme.colors
    var open by rememberSaveable { mutableStateOf(false) }
    val done = tasks.count { it.state == TaskState.DONE }
    val current = tasks.firstOrNull { it.state == TaskState.WORKING }
        ?: tasks.firstOrNull { it.state == TaskState.PENDING }
    val turn by animateFloatAsState(if (open) 90f else 0f, snappy(), label = "tasks chevron")
    val spoken = pluralStringResource(R.plurals.chat_tasks_done, done, done, tasks.size)
    val action = stringResource(if (open) R.string.chat_hide_tasks else R.string.chat_show_tasks)
    Column(
        modifier.fillMaxWidth().raised(colors, RoundedCornerShape(Radius.control)).padding(horizontal = 12.dp)
    ) {
        Row(
            Modifier.fillMaxWidth().heightIn(min = 44.dp).clickable(
                remember { MutableInteractionSource() },
                indication = null,
                role = Role.Button,
                onClickLabel = action
            ) { open = !open }.semantics(mergeDescendants = true) { contentDescription = spoken },
            verticalAlignment = Alignment.CenterVertically
        ) {
            AppIcon(AppSymbol.TASKS, Modifier.size(12.dp), tint = colors.inkMuted)
            Spacer(Modifier.width(7.dp))
            RollingText("$done/${tasks.size}", ChatType.monoCaption, colors.inkMuted)
            Spacer(Modifier.width(8.dp))
            Box(Modifier.weight(1f)) {
                if (!open && current != null) RollingText(current.text, KodosiType.footnote, colors.ink)
            }
            Spacer(Modifier.width(6.dp))
            AppIcon(
                AppSymbol.DISCLOSURE,
                Modifier.size(8.dp).graphicsLayer {
                    rotationZ = turn
                },
                tint = colors.inkFaint
            )
        }
        Unfolding(open) {
            Column(Modifier.padding(bottom = 10.dp), verticalArrangement = Arrangement.spacedBy(5.dp)) {
                tasks.forEach { task -> TaskLine(task) }
            }
        }
    }
}

@Composable
private fun TaskLine(task: ChatTask) {
    val colors = KodosiTheme.colors
    Row(verticalAlignment = Alignment.CenterVertically) {
        Box(Modifier.size(14.dp), contentAlignment = Alignment.Center) {
            when (task.state) {
                TaskState.DONE -> StatusSign(StatusForm.DONE, 10.dp)

                TaskState.WORKING -> Canvas(Modifier.size(7.dp)) { drawCircle(colors.ink) }

                TaskState.PENDING -> Canvas(Modifier.size(8.dp)) {
                    drawCircle(colors.inkFaint, style = Stroke(1.2.dp.toPx()))
                }
            }
        }
        Spacer(Modifier.width(8.dp))
        Text(
            task.text,
            style = KodosiType.footnote,
            color = if (task.state == TaskState.WORKING) colors.ink else colors.inkMuted
        )
    }
}

@Composable
private fun ChatHelpers(helpers: List<ChatHelper>, agent: AgentKind, modifier: Modifier = Modifier) {
    val colors = KodosiTheme.colors
    var open by rememberSaveable { mutableStateOf(false) }
    var saying by rememberSaveable { mutableStateOf(emptySet<String>()) }
    val turn by animateFloatAsState(if (open) 90f else 0f, snappy(), label = "helpers chevron")
    val action = stringResource(if (open) R.string.chat_hide_helpers else R.string.chat_show_helpers)
    Column(
        modifier.fillMaxWidth().raised(colors, RoundedCornerShape(Radius.control)).padding(horizontal = 12.dp)
    ) {
        Row(
            Modifier.fillMaxWidth().heightIn(min = 44.dp).clickable(
                remember { MutableInteractionSource() },
                indication = null,
                role = Role.Button,
                onClickLabel = action
            ) { open = !open },
            verticalAlignment = Alignment.CenterVertically
        ) {
            AppIcon(AppSymbol.AGENTS, Modifier.size(12.dp), tint = colors.inkMuted)
            Spacer(Modifier.width(7.dp))
            Text(
                pluralStringResource(R.plurals.chat_helpers, helpers.size, helpers.size),
                style = KodosiType.footnote,
                color = colors.inkMuted,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f)
            )
            Spacer(Modifier.width(6.dp))
            AppIcon(
                AppSymbol.DISCLOSURE,
                Modifier.size(8.dp).graphicsLayer {
                    rotationZ = turn
                },
                tint = colors.inkFaint
            )
        }
        Unfolding(open) {
            Column(Modifier.padding(bottom = 10.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                helpers.forEach { helper ->
                    key(helper.id) {
                        HelperLine(helper, agent, helper.id in saying) {
                            saying = if (helper.id in saying) saying - helper.id else saying + helper.id
                        }
                    }
                }
            }
        }
    }
}

private val HelperSteps = KodosiType.caption.copy(fontWeight = FontWeight.Normal, fontFeatureSettings = "tnum")

@Composable
private fun HelperLine(helper: ChatHelper, agent: AgentKind, says: Boolean, press: () -> Unit) {
    val colors = KodosiTheme.colors
    val action = stringResource(if (says) R.string.chat_hide_helper_said else R.string.chat_show_helper_said)
    val title = buildAnnotatedString {
        if (helper.name.isNotEmpty()) withStyle(SpanStyle(fontWeight = FontWeight.SemiBold)) { append(helper.name) }
        when {
            helper.task.isEmpty() -> Unit
            helper.name.isEmpty() -> append(helper.task)
            else -> withStyle(SpanStyle(color = colors.inkMuted)) { append(" ${helper.task}") }
        }
    }
    val row = Modifier.fillMaxWidth()
    Row(
        if (helper.said.isEmpty()) {
            row
        } else {
            row.clickable(
                remember { MutableInteractionSource() },
                indication = null,
                role = Role.Button,
                onClickLabel = action,
                onClick = press
            )
        }
    ) {
        AgentMark(agent, 18.dp, activity = MarkActivity.WORKING)
        Spacer(Modifier.width(8.dp))
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Text(title, style = KodosiType.footnote, color = colors.ink, maxLines = 1, overflow = TextOverflow.Ellipsis)
            if (helper.doing != null || helper.steps > 0) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    helper.doing?.let { step ->
                        AppIcon(ChatWords.symbol(step.kind), Modifier.size(11.dp), tint = colors.inkFaint)
                        Spacer(Modifier.width(6.dp))
                        Text(
                            step.target,
                            style = ChatType.monoCaption,
                            color = colors.inkMuted,
                            maxLines = 1,
                            overflow = TextOverflow.MiddleEllipsis,
                            modifier = Modifier.weight(1f, fill = false)
                        )
                        Spacer(Modifier.width(6.dp))
                    }
                    if (helper.steps > 0) {
                        Text(
                            pluralStringResource(R.plurals.chat_steps, helper.steps, helper.steps),
                            style = HelperSteps,
                            color = colors.inkFaint,
                            maxLines = 1,
                            softWrap = false
                        )
                    }
                }
            }
            Unfolding(says && helper.said.isNotEmpty()) {
                Text(
                    rememberLines(helper.said),
                    style = KodosiType.footnote,
                    color = colors.inkMuted,
                    maxLines = 6,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.padding(top = 2.dp)
                )
            }
        }
    }
}

private class FactsMenus(
    val model: Boolean,
    val setModel: (Boolean) -> Unit,
    val usage: Boolean,
    val setUsage: (Boolean) -> Unit,
    val agent: @Composable () -> Unit
)

@Composable
private fun ChatFactKeys(
    facts: ChatFacts,
    models: KnownModels,
    changesAgent: Boolean,
    menus: FactsMenus,
    openSettings: (() -> Unit)?
) {
    SubcomposeLayout { constraints ->
        val form = listOf(FactsForm.WHOLE, FactsForm.SHORT, FactsForm.TIGHT).firstOrNull { form ->
            val width = subcompose(form) { FactsLine(facts, models, form, changesAgent, null, openSettings) }
                .maxOfOrNull { it.measure(Constraints()).width } ?: 0
            width <= constraints.maxWidth
        } ?: FactsForm.LEAST
        val shown = subcompose(Unit) { FactsLine(facts, models, form, changesAgent, menus, openSettings) }
            .map { it.measure(constraints.copy(minWidth = 0, minHeight = 0)) }
        layout(constraints.maxWidth, shown.maxOfOrNull { it.height } ?: 0) {
            shown.forEach { it.placeRelative(0, 0) }
        }
    }
}

@Composable
private fun FactsLine(
    facts: ChatFacts,
    models: KnownModels,
    form: FactsForm,
    changesAgent: Boolean,
    menus: FactsMenus?,
    openSettings: (() -> Unit)?
) {
    val model = facts.model
    val mode = facts.mode
    Row(verticalAlignment = Alignment.CenterVertically) {
        if (model != null) {
            ChatModelKey(
                models.label(model),
                facts.effort,
                models.levels(model),
                mode,
                form,
                changesAgent,
                menus?.model == true,
                menus?.setModel ?: {},
                menus?.agent,
                if (form == FactsForm.LEAST) Modifier.weight(1f, fill = false) else Modifier
            )
        } else if (mode != null) {
            Tipped(ChatWords.mode(mode)) {
                FactKey(null, open = false) { ChatModeLabel(mode, form == FactsForm.WHOLE, FactWords) }
            }
        }
        if (facts.hasUsage) {
            ChatUsageKey(facts, form, menus?.usage == true, menus?.setUsage ?: {}, menus != null)
        }
        if (openSettings != null) {
            val words = stringResource(R.string.settings)
            FactKey({
                if (menus != null) {
                    openSettings()
                }
            }, open = false, Modifier.semantics { contentDescription = words }) {
                AppIcon(AppSymbol.SETTINGS, Modifier.size(14.dp), tint = LocalContentColor.current)
            }
        }
        if (facts.background > 0) {
            FactKey(null, open = false) {
                Count(
                    AppSymbol.SYNC,
                    facts.background,
                    pluralStringResource(R.plurals.chat_background_commands, facts.background, facts.background)
                )
            }
        }
    }
}

@Composable
private fun Count(symbol: AppSymbol, count: Int, words: String) {
    val colors = KodosiTheme.colors
    Tipped(words) {
        Row(
            Modifier.clearAndSetSemantics { contentDescription = words },
            verticalAlignment = Alignment.CenterVertically
        ) {
            AppIcon(symbol, Modifier.size(14.dp), tint = colors.inkMuted)
            Spacer(Modifier.width(4.dp))
            Text("$count", style = FactWords, color = colors.inkMuted, maxLines = 1)
        }
    }
}

@Composable
internal fun EffortBars(level: Int, count: Int, modifier: Modifier = Modifier) {
    val colors = KodosiTheme.colors
    val quiet = lerp(colors.surface, colors.ink, 0.2f)
    Canvas(modifier.size(width = (count * 4 - 1.5f).dp, height = 10.dp)) {
        val bar = 2.5.dp.toPx()
        val gap = 1.5.dp.toPx()
        for (index in 0 until count) {
            val height = size.height * (0.35f + 0.65f * index / (count - 1).coerceAtLeast(1))
            drawRoundRect(
                if (index <= level) colors.accent else quiet,
                topLeft = Offset(index * (bar + gap), size.height - height),
                size = Size(bar, height),
                cornerRadius = CornerRadius(bar * 0.4f)
            )
        }
    }
}

@Composable
internal fun UsageDial(limit: UsageLimit, size: Dp) {
    val colors = KodosiTheme.colors
    Box(Modifier.size(size), contentAlignment = Alignment.Center) {
        UsageRing(limit.used / 100f, limit.level, Modifier.size(size))
        Text(
            "${limit.used}",
            style = ChatType.monoCaption.copy(fontSize = with(LocalDensity.current) { (size * 0.36f).toSp() }),
            color = if (limit.level == UsageLevel.NORMAL) colors.ink else limit.level.tint(),
            maxLines = 1
        )
    }
}

@Composable
internal fun UsageRing(used: Float, level: UsageLevel, modifier: Modifier = Modifier, stroke: Dp = 1.75.dp) {
    val colors = KodosiTheme.colors
    val track = lerp(colors.surface, colors.ink, 0.12f)
    val tint = if (level == UsageLevel.NORMAL) colors.inkMuted else level.tint()
    val drawn by animateFloatAsState(used.coerceIn(0f, 1f), snappy(), label = "usage")
    Canvas(modifier) {
        val line = Stroke(stroke.toPx(), cap = StrokeCap.Round)
        val inset = line.width / 2
        val box = Size(size.width - line.width, size.height - line.width)
        drawArc(track, 0f, 360f, false, Offset(inset, inset), box, style = Stroke(line.width))
        if (drawn > 0f) drawArc(tint, -90f, 360f * drawn, false, Offset(inset, inset), box, style = line)
    }
}

@Composable
internal fun UsageLevel.tint() = when (this) {
    UsageLevel.NORMAL -> KodosiTheme.colors.inkMuted
    UsageLevel.NEAR -> KodosiTheme.colors.caution
    UsageLevel.REACHED -> KodosiTheme.colors.danger
}

@Composable
private fun Tipped(words: String, content: @Composable () -> Unit) {
    val colors = KodosiTheme.colors
    val haptics = LocalHapticFeedback.current
    var shown by remember { mutableStateOf(false) }
    val lift = with(LocalDensity.current) { 34.dp.roundToPx() }
    LaunchedEffect(shown) {
        if (shown) {
            delay(1600)
            shown = false
        }
    }
    Box(
        Modifier.heightIn(min = 36.dp).semantics(mergeDescendants = true) { contentDescription = words }
            .pointerInput(words) {
                detectTapGestures(onLongPress = {
                    haptics.performHapticFeedback(HapticFeedbackType.LongPress)
                    shown = true
                })
            },
        contentAlignment = Alignment.Center
    ) {
        content()
        if (shown) {
            Popup(alignment = Alignment.TopCenter, offset = IntOffset(0, -lift)) {
                Text(
                    words,
                    style = KodosiType.caption,
                    color = colors.ink,
                    maxLines = 1,
                    modifier = Modifier.raised(colors, RoundedCornerShape(Radius.sm), elevation = Elevation.FLOATING)
                        .padding(horizontal = 10.dp, vertical = 6.dp)
                )
            }
        }
    }
}
