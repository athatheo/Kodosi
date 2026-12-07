package com.kodosi.mobile.chat

import android.content.ClipData
import android.content.ClipboardManager
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.absoluteOffset
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.text.selection.SelectionState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.positionInRoot
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.round
import com.kodosi.mobile.R
import com.kodosi.mobile.sessions.AgentKind
import com.kodosi.mobile.sessions.StatusForm
import com.kodosi.mobile.sessions.agentLabel
import com.kodosi.mobile.ui.ActionIcon
import com.kodosi.mobile.ui.AgentMark
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.KodosiMenu
import com.kodosi.mobile.ui.KodosiMenuItem
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.LatestKey
import com.kodosi.mobile.ui.MarkActivity
import com.kodosi.mobile.ui.PersonAvatar
import com.kodosi.mobile.ui.ProjectMark
import com.kodosi.mobile.ui.SelectableWords
import com.kodosi.mobile.ui.StatusSign
import com.kodosi.mobile.ui.fade
import com.kodosi.mobile.ui.paperEdge
import com.kodosi.mobile.ui.raised
import com.kodosi.mobile.ui.rememberEndFollowing
import com.kodosi.mobile.ui.snappy
import com.kodosi.mobile.ui.tint
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch

private sealed interface ThreadEntry {
    val key: String

    data class Day(override val key: String, val at: Long) : ThreadEntry

    data class Person(
        val row: ChatRow,
        val words: ChatRow.Kind.Person,
        val mine: Boolean,
        val opens: Boolean,
        val closes: Boolean
    ) : ThreadEntry {
        override val key: String get() = row.id
    }

    data class Head(override val key: String, val at: Long, val working: Boolean) : ThreadEntry

    data class Agent(val row: ChatRow) : ThreadEntry {
        override val key: String get() = row.id
    }

    data class Compacted(val row: ChatRow) : ThreadEntry {
        override val key: String get() = row.id
    }

    data object Live : ThreadEntry {
        override val key = "live"
    }
}

private class Arrived {
    val keys = mutableSetOf<String>()
    private var settled = false

    fun settle(shown: List<String>) {
        if (settled) return
        keys += shown
        settled = true
    }

    fun fresh(key: String) = settled && key !in keys
}

private fun entries(rows: List<ChatRow>, me: String?, working: Boolean, now: Boolean): List<ThreadEntry> = buildList {
    var anchor = "start"
    var grouped = false
    var at: Long? = null
    for (row in rows) {
        if (row.at > 0) {
            if (at?.let { ChatWords.sameDay(it, row.at) } != true) add(ThreadEntry.Day("day.${row.id}", row.at))
            at = row.at
        }
        when (val kind = row.kind) {
            is ChatRow.Kind.Person -> {
                grouped = false
                anchor = row.id
                val mine = kind.relay == null && (me == null || kind.by == null || kind.by.id == me)
                val previous = (lastOrNull() as? ThreadEntry.Person)
                    ?.takeIf {
                        it.words.relay == null && kind.relay == null && it.mine == mine &&
                            it.words.by?.id == kind.by?.id
                    }
                if (previous != null) this[lastIndex] = previous.copy(closes = false)
                add(ThreadEntry.Person(row, kind, mine, opens = previous == null, closes = true))
            }

            is ChatRow.Kind.Note if kind.note is ChatNote.Compacted -> {
                grouped = false
                anchor = row.id
                add(ThreadEntry.Compacted(row))
            }

            else -> {
                if (!grouped) add(ThreadEntry.Head("head.$anchor", row.at, working = false))
                grouped = true
                add(ThreadEntry.Agent(row))
            }
        }
    }
    if (working || now) {
        if (!grouped) {
            val started = rows.lastOrNull()?.at?.takeIf { it > 0 } ?: System.currentTimeMillis()
            add(ThreadEntry.Head("head.$anchor", started, working = false))
        }
        if (now) add(ThreadEntry.Live)
        val head = indexOfLast { it is ThreadEntry.Head }
        this[head] = (this[head] as ThreadEntry.Head).copy(working = working)
    }
}

private fun showsNow(view: ChatView, rows: List<ChatRow>): Boolean {
    if (view.state != ChatState.WORKING || view.asks.isNotEmpty()) return false
    return rows.none { row ->
        when (val kind = row.kind) {
            is ChatRow.Kind.Answer -> kind.live && (view.now == null || view.now == ChatNow.Writing)
            is ChatRow.Kind.Plan -> kind.live
            is ChatRow.Kind.Reasoning -> kind.live && (view.now == null || view.now == ChatNow.Thinking)
            else -> false
        }
    }
}

@Composable
internal fun ChatThread(
    view: ChatView,
    agent: AgentKind,
    me: String?,
    sent: Int,
    terminals: MentionSessions,
    hideKeyboard: () -> Unit,
    openFile: (String) -> Unit,
    finding: Boolean,
    closeFind: () -> Unit,
    modifier: Modifier = Modifier
) {
    val rows = remember(view.items, view.working) { ChatRow.rows(view.items, view.working) }
    val working = view.state == ChatState.WORKING
    val now = showsNow(view, rows)
    val entries = remember(rows, me, working, now) { entries(rows, me, working, now) }
    val list = rememberLazyListState(initialFirstVisibleItemIndex = entries.size)
    val following = rememberEndFollowing(list, entries.size)
    val query = rememberTextFieldState()
    val needle = if (finding) query.text.trim().toString() else ""
    val matches = remember(entries, needle) {
        if (needle.isEmpty()) {
            emptyList()
        } else {
            entries.flatMapIndexed { index, entry ->
                val row = when (entry) {
                    is ThreadEntry.Agent -> entry.row
                    is ThreadEntry.Person -> entry.row
                    else -> null
                }
                row?.matchTargets(needle)?.map { ChatFindHit(index, it) }.orEmpty()
            }
        }
    }
    var match by rememberSaveable(needle) { mutableIntStateOf(0) }
    val current = match.coerceAtMost(matches.lastIndex)
    val matchHit = matches.getOrNull(current)
    val matchRow = matchHit?.entryIndex
    val latestAnswerId = remember(rows) {
        rows.lastOrNull { row ->
            when (val k = row.kind) {
                is ChatRow.Kind.Ended -> k.words != null
                is ChatRow.Kind.Answer -> k.end != null
                is ChatRow.Kind.Plan -> k.end != null
                else -> false
            }
        }?.id
    }
    LaunchedEffect(matchHit, needle) {
        if (matchRow != null) {
            following.on = false
            list.scrollToItem(matchRow)
        }
    }
    var tail by remember { mutableIntStateOf(0) }
    val end by rememberUpdatedState(entries.size)
    val newest by rememberUpdatedState(entries.indexOfLast { it is ThreadEntry.Person })
    val arrived = remember { Arrived() }
    val loaded = view.chat != null
    SideEffect { if (loaded) arrived.settle(entries.map { it.key }) }
    LaunchedEffect(sent) {
        if (sent == 0) return@LaunchedEffect
        following.on = true
        list.animateScrollToItem(end)
    }
    LaunchedEffect(list) {
        snapshotFlow {
            val info = list.layoutInfo
            val visible = info.visibleItemsInfo
            val start = visible.firstOrNull { it.index == newest }
            val last = visible.firstOrNull { it.index == end - 1 }
            when {
                newest < 0 -> 0

                start != null && last != null ->
                    info.viewportEndOffset - info.viewportStartOffset - (last.offset + last.size - start.offset)

                last != null && (visible.firstOrNull()?.index ?: 0) > newest -> 0

                else -> null
            }
        }.filterNotNull().collect { tail = it.coerceAtLeast(0) }
    }
    val window = LocalView.current
    val density = LocalDensity.current
    val keyboard = WindowInsets.ime
    var top by remember { mutableFloatStateOf(0f) }
    Column(modifier) {
        if (finding) {
            ChatFind(query, matches.size, current + 1, move = { step ->
                if (matches.isNotEmpty()) match = (current + step).mod(matches.size)
            }, close = closeFind)
        }
        Box(
            Modifier.fillMaxSize().onGloballyPositioned { top = it.positionInRoot().y }.pointerInput(Unit) {
                awaitEachGesture {
                    val down = awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
                    do {
                        val change =
                            awaitPointerEvent(PointerEventPass.Initial).changes.firstOrNull { it.id == down.id }
                                ?: break
                        val raised = keyboard.getBottom(density)
                        val below = top + change.position.y >= window.height - raised
                        if (raised > 0 && below && change.position.y > change.previousPosition.y) {
                            hideKeyboard()
                            break
                        }
                    } while (change.pressed)
                }
            }
        ) {
            LazyColumn(Modifier.fillMaxSize().nestedScroll(following), state = list) {
                items(entries, key = { it.key }) { entry ->
                    val fresh = remember { arrived.fresh(entry.key) }
                    SideEffect { arrived.keys += entry.key }
                    val selected = matchHit != null && entries[matchHit.entryIndex].key == entry.key
                    val target = if (selected) matchHit.targetId else null
                    Rising(
                        fresh,
                        Modifier.fillMaxWidth().padding(horizontal = 14.dp).matchMark(selected).animateItem(
                            fadeInSpec = null,
                            placementSpec = snappy(),
                            fadeOutSpec = fade()
                        )
                    ) {
                        Entry(entry, view, agent, terminals, latestAnswerId, target, openFile) { following.on = false }
                    }
                }
                item(key = "tail") {
                    Spacer(Modifier.height(with(density) { maxOf(tail, 12.dp.roundToPx()).toDp() }))
                }
            }
            if (loaded && rows.isEmpty() && view.state != ChatState.WORKING) {
                AgentMark(agent, 40.dp, Modifier.align(Alignment.Center))
            }
            LatestKey(following, list, end, Modifier.align(Alignment.BottomCenter))
        }
    }
}

@Composable
private fun Entry(
    entry: ThreadEntry,
    view: ChatView,
    agent: AgentKind,
    terminals: MentionSessions,
    latestAnswerId: String?,
    findTarget: String?,
    openFile: (String) -> Unit,
    hold: () -> Unit
) {
    val colors = KodosiTheme.colors
    when (entry) {
        is ThreadEntry.Day ->
            DayCapsule(ChatWords.day(entry.at), Modifier.fillMaxWidth().padding(top = 16.dp, bottom = 4.dp))

        is ThreadEntry.Person -> when {
            entry.words.relay != null -> Relayed(entry, entry.words.relay, terminals, hold)
            entry.mine -> Mine(entry, terminals, hold)
            else -> Theirs(entry, terminals, hold)
        }

        is ThreadEntry.Head -> Row(Modifier.padding(top = 16.dp), verticalAlignment = Alignment.CenterVertically) {
            AgentMark(agent, 18.dp, activity = if (entry.working) MarkActivity.WORKING else MarkActivity.AWAKE)
            Spacer(Modifier.width(6.dp))
            Text(agentLabel(agent), style = KodosiType.subhead, color = colors.ink, maxLines = 1)
            Spacer(Modifier.width(6.dp))
            if (entry.at > 0) {
                Text(ChatWords.time(entry.at), style = KodosiType.caption, color = colors.inkFaint, maxLines = 1)
            }
        }

        is ThreadEntry.Agent -> Box(Modifier.fillMaxWidth().padding(top = 6.dp)) {
            AgentRow(entry.row, entry.row.id == latestAnswerId, findTarget, openFile, hold)
        }

        is ThreadEntry.Compacted ->
            DayCapsule(stringResource(R.string.chat_compacted), Modifier.fillMaxWidth().padding(vertical = 12.dp))

        ThreadEntry.Live -> RollingText(
            ChatWords.now(view),
            KodosiType.caption,
            colors.inkMuted,
            Modifier.padding(top = 8.dp, bottom = 4.dp)
        )
    }
}

@Composable
private fun AgentRow(row: ChatRow, latest: Boolean, findTarget: String?, openFile: (String) -> Unit, hold: () -> Unit) {
    val colors = KodosiTheme.colors
    when (val kind = row.kind) {
        is ChatRow.Kind.Work -> ChatWork(kind.items, kind.ms, findTarget, hold)

        is ChatRow.Kind.Reasoning -> Reasoning(row.id, kind.text, kind.live, hold, reveal = findTarget == row.id)

        is ChatRow.Kind.CanvasFile -> CanvasResult(kind.name, kind.key in LocalProseShown.current) {
            openFile(kind.key)
        }

        is ChatRow.Kind.Sources -> Sources(row.id, kind.sources, hold, reveal = findTarget == row.id)

        is ChatRow.Kind.Answer -> Column {
            Answer(kind.text, kind.live, hold)
            kind.end?.let { TurnFoot(it, if (latest) kind.text else null) }
        }

        is ChatRow.Kind.Plan -> Column {
            Row(verticalAlignment = Alignment.CenterVertically) {
                AppIcon(AppSymbol.TASKS, Modifier.size(11.dp), tint = colors.inkFaint)
                Spacer(Modifier.width(5.dp))
                Text(stringResource(R.string.chat_mode_plan), style = KodosiType.caption, color = colors.inkFaint)
            }
            Spacer(Modifier.height(6.dp))
            Answer(kind.text, kind.live, hold)
            kind.end?.let { TurnFoot(it, if (latest) kind.text else null) }
        }

        is ChatRow.Kind.Ended -> TurnFoot(kind.end, if (latest) kind.words else null)

        is ChatRow.Kind.Pictures -> ShownPictures(kind.pictures, kind.text)

        is ChatRow.Kind.Note -> when (val note = kind.note) {
            is ChatNote.Failed -> Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    StatusSign(StatusForm.FAILED, 12.dp)
                    Spacer(Modifier.width(6.dp))
                    Text(note.error, style = ChatType.monoCaption, color = colors.ink)
                }
                if (note.text.isNotEmpty()) SelectableWords(note.text)
            }

            ChatNote.SignedOut -> Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    StatusSign(StatusForm.KEY, 12.dp)
                    Spacer(Modifier.width(6.dp))
                    Text(stringResource(R.string.sign_key), style = KodosiType.caption, color = colors.ink)
                }
                Text(
                    stringResource(R.string.chat_signed_out_detail),
                    style = KodosiType.caption,
                    color = colors.inkMuted
                )
            }

            is ChatNote.Recap -> Row(Modifier.fillMaxWidth().semantics(mergeDescendants = true) {}) {
                AppIcon(AppSymbol.TEXT_APPEND, Modifier.padding(top = 3.dp).size(12.dp), tint = colors.inkFaint)
                Spacer(Modifier.width(8.dp))
                Column(verticalArrangement = Arrangement.spacedBy(3.dp)) {
                    Text(
                        stringResource(R.string.chat_recap),
                        style = KodosiType.footnote,
                        fontWeight = FontWeight.SemiBold,
                        color = colors.inkMuted
                    )
                    SelectionContainer {
                        Text(note.text, style = KodosiType.footnote, color = colors.inkMuted)
                    }
                }
            }

            ChatNote.Compacted -> Unit
        }

        is ChatRow.Kind.Person -> Unit
    }
}

@Composable
private fun TurnFoot(end: ChatRow.End, words: String?) {
    val colors = KodosiTheme.colors
    Row(
        Modifier.heightIn(
            min = if (words ==
                null
            ) {
                0.dp
            } else {
                FootHeight
            }
        ),
        verticalAlignment = Alignment.CenterVertically
    ) {
        if (words != null) MessageKeys(words)
        val tag = when (end.how) {
            TurnEnd.STOPPED -> R.string.chat_stopped
            TurnEnd.FAILED -> R.string.sign_failed
            TurnEnd.REFUSED -> R.string.chat_refused
            TurnEnd.DONE -> null
        }
        tag?.let {
            Capsule(stringResource(it))
            Spacer(Modifier.width(8.dp))
        }
        if (end.ms >= ChatRow.LONG_TURN_MS) {
            Text(
                stringResource(R.string.chat_worked_for, ChatWords.duration(end.ms)),
                style = KodosiType.caption,
                color = colors.inkFaint
            )
        }
    }
}

private val FootHeight = 48.dp

private val FootKeyInset = (-4).dp

@Composable
internal fun MessageKeys(text: String) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val reads = MessageReader.reading == text
    Row(
        Modifier.height(FootHeight).offset(x = FootKeyInset),
        horizontalArrangement = Arrangement.spacedBy(2.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        CopyKey(text, 30.dp)
        ActionIcon(
            if (reads) AppSymbol.STOP else AppSymbol.SPEAKER,
            if (reads) R.string.stop_reading else R.string.read_aloud,
            { if (reads) MessageReader.stop() else scope.launch { MessageReader.read(context, text) } },
            face = 30.dp,
            solid = reads
        )
    }
}

@Composable
private fun Answer(text: String, live: Boolean, hold: () -> Unit) {
    MessageActions(text, hold, Modifier.fillMaxWidth(), live = live) { ChatProse(text, live) }
}

@Composable
private fun Mine(entry: ThreadEntry.Person, terminals: MentionSessions, hold: () -> Unit) {
    val colors = KodosiTheme.colors
    Column(
        Modifier.fillMaxWidth().padding(start = 48.dp, top = if (entry.opens) 16.dp else 4.dp),
        horizontalAlignment = Alignment.End,
        verticalArrangement = Arrangement.spacedBy(4.dp)
    ) {
        MessageActions(
            entry.words.text,
            hold,
            Modifier.widthIn(max = 640.dp).raised(colors, MineShape, fill = colors.lifted)
        ) {
            Box(Modifier.padding(horizontal = 12.dp, vertical = 8.dp)) {
                PersonSaid(entry.words, colors.lifted, terminals)
            }
        }
        if (entry.closes && entry.row.at > 0) {
            Text(ChatWords.time(entry.row.at), style = KodosiType.caption, color = colors.inkFaint)
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Relayed(entry: ThreadEntry.Person, relay: ChatRelay, terminals: MentionSessions, hold: () -> Unit) {
    val colors = KodosiTheme.colors
    val isAgent = relay.agentLabel.isNotEmpty() || relay.agent.isNotEmpty()
    val kind = remember(relay.agent, relay.agentLabel) {
        AgentKind.of(relay.agent.ifEmpty { relay.agentLabel })
    }
    val peerId = remember(relay.session, terminals.ids) {
        if (relay.session.isEmpty()) {
            null
        } else {
            terminals.ids[relay.session]
                ?: terminals.ids.entries.firstOrNull { it.key.equals(relay.session, ignoreCase = true) }?.value
        }
    }
    val stripeColor = when {
        isAgent -> kind.tint(null)
        relay.project.isNotEmpty() -> colors.accent
        else -> colors.hairline
    }
    Column(
        Modifier.fillMaxWidth().padding(start = 32.dp, top = 16.dp),
        horizontalAlignment = Alignment.End,
        verticalArrangement = Arrangement.spacedBy(5.dp)
    ) {
        FlowRow(
            horizontalArrangement = Arrangement.spacedBy(6.dp, Alignment.End),
            verticalArrangement = Arrangement.spacedBy(4.dp)
        ) {
            Box(Modifier.heightIn(min = 24.dp), contentAlignment = Alignment.Center) {
                Text(stringResource(R.string.chat_sent_by), style = KodosiType.caption, color = colors.inkFaint)
            }
            if (isAgent) {
                if (relay.session.isNotEmpty()) {
                    val chipShape = RoundedCornerShape(50)
                    Row(
                        Modifier.heightIn(min = 24.dp)
                            .raised(colors, chipShape, fill = colors.raised)
                            .clip(chipShape)
                            .then(
                                if (peerId != null) {
                                    Modifier.clickable(role = Role.Button) { terminals.open(peerId) }
                                } else {
                                    Modifier
                                }
                            )
                            .padding(horizontal = 8.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(5.dp)
                    ) {
                        AgentMark(kind, 13.dp)
                        Text(
                            relay.session,
                            style = KodosiType.caption,
                            fontWeight = FontWeight.SemiBold,
                            color = colors.ink,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis
                        )
                        if (peerId != null) {
                            AppIcon(AppSymbol.OPEN, Modifier.size(10.dp), tint = colors.inkFaint)
                        }
                    }
                } else {
                    Row(
                        Modifier.heightIn(min = 24.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(4.dp)
                    ) {
                        AgentMark(kind, 13.dp)
                        Text(
                            relay.agentLabel.ifEmpty { agentLabel(kind) },
                            style = KodosiType.caption,
                            fontWeight = FontWeight.SemiBold,
                            color = colors.ink,
                            maxLines = 1
                        )
                    }
                }
                val owner = if (relay.person.isEmpty()) {
                    stringResource(R.string.chat_your_agent)
                } else {
                    stringResource(R.string.chat_agent_of, relay.person)
                }
                val role = if (relay.session.isEmpty()) {
                    owner
                } else {
                    "${relay.agentLabel.ifEmpty { agentLabel(kind) }}, $owner"
                }
                Box(Modifier.heightIn(min = 24.dp), contentAlignment = Alignment.CenterStart) {
                    Text(role, style = KodosiType.caption, color = colors.inkMuted, maxLines = 1)
                }
            } else if (relay.count <= 1) {
                Row(
                    Modifier.heightIn(min = 24.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(5.dp)
                ) {
                    PersonAvatar(relay.person, relay.person, 15.dp)
                    Text(
                        relay.person,
                        style = KodosiType.caption,
                        fontWeight = FontWeight.SemiBold,
                        color = colors.ink,
                        maxLines = 1
                    )
                }
            }
            if (relay.project.isNotEmpty()) {
                val projShape = RoundedCornerShape(50)
                Row(
                    Modifier.heightIn(min = 24.dp)
                        .raised(colors, projShape, fill = colors.raised)
                        .padding(horizontal = 8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(5.dp)
                ) {
                    ProjectMark(relay.project, 13.dp)
                    Text(relay.project, style = KodosiType.caption, color = colors.inkMuted, maxLines = 1)
                }
            }
            if (entry.row.at > 0) {
                Box(Modifier.heightIn(min = 24.dp), contentAlignment = Alignment.CenterStart) {
                    Text(ChatWords.time(entry.row.at), style = KodosiType.caption, color = colors.inkFaint)
                }
            }
        }
        MessageActions(
            entry.words.text,
            hold,
            Modifier.widthIn(max = 640.dp)
                .raised(colors, MineShape, fill = colors.raised)
                .drawBehind {
                    val barW = 3.dp.toPx()
                    val insetX = 4.dp.toPx()
                    val insetY = 8.dp.toPx()
                    drawRoundRect(
                        color = stripeColor,
                        topLeft = Offset(size.width - insetX - barW, insetY),
                        size = Size(barW, (size.height - insetY * 2).coerceAtLeast(0f)),
                        cornerRadius = CornerRadius(barW / 2f, barW / 2f)
                    )
                }
        ) {
            Column(
                Modifier.padding(start = 12.dp, end = 15.dp, top = 8.dp, bottom = 8.dp),
                verticalArrangement = Arrangement.spacedBy(4.dp)
            ) {
                if (relay.count > 1) {
                    Text(
                        stringResource(R.string.chat_relay_batch, relay.count, relay.project),
                        style = KodosiType.body,
                        fontWeight = FontWeight.Medium,
                        color = colors.ink
                    )
                    if (relay.person.isNotEmpty()) {
                        Text(relay.person, style = KodosiType.footnote, color = colors.inkMuted)
                    }
                } else {
                    PersonSaid(entry.words, colors.raised, terminals)
                }
            }
        }
    }
}

@Composable
private fun Theirs(entry: ThreadEntry.Person, terminals: MentionSessions, hold: () -> Unit) {
    val colors = KodosiTheme.colors
    val person = entry.words.by
    Column(
        Modifier.fillMaxWidth().padding(start = 48.dp, top = if (entry.opens) 16.dp else 4.dp),
        horizontalAlignment = Alignment.End,
        verticalArrangement = Arrangement.spacedBy(4.dp)
    ) {
        if (entry.opens && person != null) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(5.dp)
            ) {
                Text(stringResource(R.string.chat_sent_by), style = KodosiType.caption, color = colors.inkFaint)
                PersonAvatar(person.name, person.id, 15.dp)
                Text(
                    person.name,
                    style = KodosiType.caption,
                    fontWeight = FontWeight.SemiBold,
                    color = colors.inkMuted,
                    maxLines = 1
                )
            }
        }
        MessageActions(
            entry.words.text,
            hold,
            Modifier.widthIn(max = 640.dp).raised(colors, MineShape, fill = colors.raised)
        ) {
            Box(Modifier.padding(horizontal = 12.dp, vertical = 8.dp)) {
                PersonSaid(entry.words, colors.raised, terminals)
            }
        }
        if (entry.closes && entry.row.at > 0) {
            Text(ChatWords.time(entry.row.at), style = KodosiType.caption, color = colors.inkFaint)
        }
    }
}

@Composable
internal fun Bubble(
    text: String,
    fill: Color,
    shape: Shape,
    hold: () -> Unit,
    modifier: Modifier = Modifier,
    live: Boolean = false,
    content: @Composable () -> Unit
) {
    MessageActions(
        text,
        hold,
        modifier.widthIn(max = 640.dp).background(fill, shape).paperEdge(KodosiTheme.colors, shape),
        live
    ) {
        Box(Modifier.padding(horizontal = 12.dp, vertical = 8.dp)) { content() }
    }
}

@Composable
internal fun MessageActions(
    text: String,
    hold: () -> Unit,
    modifier: Modifier = Modifier,
    live: Boolean = false,
    content: @Composable () -> Unit
) {
    val context = LocalContext.current
    val haptics = LocalHapticFeedback.current
    val scope = rememberCoroutineScope()
    val holding by rememberUpdatedState(hold)
    val copyLabel = stringResource(R.string.copy)
    val drafts = LocalDraftActions.current
    val quoteLabel = stringResource(R.string.chat_quote)
    val draftLabel = stringResource(R.string.chat_use_draft)
    val reads = MessageReader.reading == text
    val copies = !live && text.isNotEmpty()
    var menu by remember { mutableStateOf(false) }
    var pressed by remember { mutableStateOf(IntOffset.Zero) }
    var selecting by remember { mutableStateOf(false) }
    val selection = remember { SelectionState() }
    val copy = {
        context.getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText("", text))
    }
    LaunchedEffect(selecting) {
        if (!selecting) return@LaunchedEffect
        withFrameNanos {}
        selection.selectAll()
        snapshotFlow { selection.selectedTexts.isEmpty() }.first { it }
        selecting = false
    }
    Box(
        modifier.semantics(mergeDescendants = true) {
            if (copies) {
                customActions = buildList {
                    add(
                        CustomAccessibilityAction(copyLabel) {
                            copy()
                            true
                        }
                    )
                    if (drafts != null) {
                        add(
                            CustomAccessibilityAction(quoteLabel) {
                                drafts.quote(text)
                                true
                            }
                        )
                        if (drafts.empty) {
                            add(
                                CustomAccessibilityAction(draftLabel) {
                                    drafts.reuse(text)
                                    true
                                }
                            )
                        }
                    }
                }
            }
        }
            .then(
                if (!copies || selecting) {
                    Modifier
                } else {
                    Modifier.pointerInput(text) {
                        detectTapGestures(onLongPress = {
                            haptics.performHapticFeedback(HapticFeedbackType.LongPress)
                            holding()
                            pressed = it.round()
                            menu = true
                        })
                    }
                }
            )
    ) {
        if (selecting) SelectionContainer(selection) { content() } else content()
        Box(Modifier.absoluteOffset { pressed }) {
            KodosiMenu(menu, { menu = false }) {
                KodosiMenuItem(text = { Text(copyLabel) }, onClick = {
                    menu = false
                    copy()
                })
                KodosiMenuItem(text = { Text(stringResource(R.string.select_text)) }, onClick = {
                    menu = false
                    selecting = true
                })
                if (drafts != null) {
                    KodosiMenuItem(text = { Text(quoteLabel) }, onClick = {
                        menu = false
                        drafts.quote(text)
                    })
                    KodosiMenuItem(text = { Text(draftLabel) }, enabled = drafts.empty, onClick = {
                        menu = false
                        drafts.reuse(text)
                    })
                }
                KodosiMenuItem(text = {
                    Text(stringResource(if (reads) R.string.stop_reading else R.string.read_aloud))
                }, onClick = {
                    menu = false
                    if (reads) MessageReader.stop() else scope.launch { MessageReader.read(context, text) }
                })
            }
        }
    }
}

internal val MineShape = RoundedCornerShape(topStart = 14.dp, topEnd = 14.dp, bottomStart = 14.dp, bottomEnd = 4.dp)
private val TheirsShape = RoundedCornerShape(topStart = 14.dp, topEnd = 14.dp, bottomStart = 4.dp, bottomEnd = 14.dp)
