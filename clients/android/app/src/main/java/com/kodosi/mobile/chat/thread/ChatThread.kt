package com.kodosi.mobile.chat.thread

import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.positionInRoot
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.R
import com.kodosi.mobile.chat.Capsule
import com.kodosi.mobile.chat.ChatBody
import com.kodosi.mobile.chat.ChatEnd
import com.kodosi.mobile.chat.ChatState
import com.kodosi.mobile.chat.ChatView
import com.kodosi.mobile.chat.ChatWords
import com.kodosi.mobile.chat.DayCapsule
import com.kodosi.mobile.chat.LocalChatWritings
import com.kodosi.mobile.chat.TurnEnd
import com.kodosi.mobile.chat.WorkingLabel
import com.kodosi.mobile.chat.pictures.ShownPictures
import com.kodosi.mobile.chat.prose.ChatProse
import com.kodosi.mobile.chat.prose.LocalProseShown
import com.kodosi.mobile.chat.steps.CanvasResult
import com.kodosi.mobile.chat.steps.ChatWork
import com.kodosi.mobile.chat.steps.Reasoning
import com.kodosi.mobile.chat.steps.Sources
import com.kodosi.mobile.people.ReportTarget
import com.kodosi.mobile.sessions.AgentKind
import com.kodosi.mobile.ui.AgentMark
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.LatestKey
import com.kodosi.mobile.ui.agentLabel
import com.kodosi.mobile.ui.compactIme
import com.kodosi.mobile.ui.moving
import com.kodosi.mobile.ui.rememberEndFollowing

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
    val chat = view.chat ?: return Spacer(modifier)
    val starting = remember(chat.queued) { chat.queued.firstOrNull { it.starting } }
    val now = chat.now != null
    val rows = remember(chat.items, chat.rows, starting, me, now) { chatRows(chat, me) }
    val list = rememberLazyListState(initialFirstVisibleItemIndex = rows.size)
    val following = rememberEndFollowing(list, rows.size)
    val find = rememberThreadFind(rows, finding, list, following, LocalChatWritings.current) { index, row, needle ->
        row.findCandidates(index, needle)
    }
    val latestAnswerId = remember(rows) {
        rows.lastOrNull {
            (it is ChatRow.Foot && it.words != null) || (it is ChatRow.Item && it.words != null && it.end != null)
        }?.id
    }
    val end by rememberUpdatedState(rows.size)
    LaunchedEffect(sent) {
        if (sent == 0) return@LaunchedEffect
        following.on = true
        list.animateScrollToItem(end)
    }
    val window = LocalView.current
    val density = LocalDensity.current
    val keyboard = WindowInsets.ime
    val compact = compactIme()
    var top by remember { mutableFloatStateOf(0f) }
    val doing = if (now) ChatWords.now(view) else ""
    Column(modifier) {
        ChatFind(find, closeFind)
        Box(
            Modifier.weight(1f).fillMaxWidth().onGloballyPositioned { top = it.positionInRoot().y }.pointerInput(Unit) {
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
                itemsIndexed(
                    rows,
                    key = { _, row -> row.id },
                    contentType = { _, row -> if (row is ChatRow.Item) row.body::class else row::class }
                ) { index, row ->
                    val hit = find.hit(index)
                    val found = hit != null && (hit.targetId == row.id || row is ChatRow.Person)
                    Box(Modifier.fillMaxWidth().padding(horizontal = 14.dp).matchMark(found).moving(this)) {
                        CompositionLocalProvider(LocalFindPassage provides find.passage(found)) {
                            ThreadRow(row, doing, agent, terminals, row.id == latestAnswerId, hit, openFile) {
                                following.on = false
                            }
                        }
                    }
                }
                item(key = "tail") {
                    Spacer(Modifier.height(if (compact) 4.dp else 16.dp))
                }
            }
            if (rows.isEmpty() && view.state != ChatState.WORKING) {
                AgentMark(agent, 40.dp, Modifier.align(Alignment.Center))
            }
        }
        if (!finding && !compact) {
            LatestKey({ following.behind }, Modifier.align(Alignment.CenterHorizontally)) {
                following.on = true
                list.animateScrollToItem(end)
            }
        }
    }
}

@Composable
private fun ThreadRow(
    row: ChatRow,
    doing: String,
    agent: AgentKind,
    terminals: MentionSessions,
    latest: Boolean,
    findHit: ChatFindHit?,
    openFile: (String) -> Unit,
    hold: () -> Unit
) {
    val colors = KodosiTheme.colors
    when (row) {
        is ChatRow.Day -> DayCapsule(ChatWords.day(row.at), Modifier.fillMaxWidth().padding(top = 16.dp, bottom = 4.dp))

        is ChatRow.Person ->
            if (row.said.relay != null) {
                Relayed(row, row.said.relay, terminals, hold)
            } else {
                Said(row, terminals, revealNote = findHit?.targetId == noteOf(row.id), hold)
            }

        is ChatRow.Head -> Row(Modifier.padding(top = 16.dp), verticalAlignment = Alignment.CenterVertically) {
            AgentMark(agent, 18.dp)
            Spacer(Modifier.width(6.dp))
            Text(agentLabel(agent), style = KodosiType.subhead, color = colors.ink, maxLines = 1)
            Spacer(Modifier.width(6.dp))
            if (row.at > 0) {
                Text(ChatWords.time(row.at), style = KodosiType.caption, color = colors.inkFaint, maxLines = 1)
            }
        }

        is ChatRow.Work -> Box(Modifier.fillMaxWidth().padding(top = 6.dp)) {
            ChatWork(row.items, row.trail, findHit, hold)
        }

        is ChatRow.Item -> Box(Modifier.fillMaxWidth().padding(top = if (row.apart) 0.dp else 6.dp)) {
            AgentItem(row, latest, reveal = findHit?.targetId == row.id, openFile, hold)
        }

        is ChatRow.Foot -> Box(Modifier.fillMaxWidth().padding(top = 6.dp)) {
            TurnFoot(row.end, row.words.takeIf { latest })
        }

        ChatRow.Now -> WorkingLabel(doing, Modifier.padding(top = 8.dp, bottom = 4.dp))
    }
}

@Composable
private fun AgentItem(
    row: ChatRow.Item,
    latest: Boolean,
    reveal: Boolean,
    openFile: (String) -> Unit,
    hold: () -> Unit
) {
    val colors = KodosiTheme.colors
    when (val body = row.body) {
        is ChatBody.Reasoning ->
            Reasoning(row.id, body.text, true, hold, reveal = reveal, writing = LocalChatWritings.current(row.id))

        is ChatBody.CanvasFile -> CanvasResult(body.name, body.key in LocalProseShown.current) { openFile(body.key) }

        is ChatBody.Sources -> Sources(row.id, body.sources, hold, reveal)

        is ChatBody.Text, is ChatBody.Tool -> Column {
            val words = row.words.orEmpty()
            if (body is ChatBody.Tool) {
                Row(Modifier.padding(bottom = 6.dp), verticalAlignment = Alignment.CenterVertically) {
                    AppIcon(AppSymbol.TASKS, Modifier.size(11.dp), tint = colors.inkFaint)
                    Spacer(Modifier.width(5.dp))
                    Text(stringResource(R.string.chat_mode_plan), style = KodosiType.caption, color = colors.inkFaint)
                }
            }
            MessageActions(words, hold, Modifier.fillMaxWidth(), row.live, ReportTarget.Reply(words)) {
                ChatProse(words, row.live, writing = if (row.live) LocalChatWritings.current(row.id) else null)
            }
            row.end?.let { TurnFoot(it, words.takeIf { latest }) }
        }

        is ChatBody.Pictures -> ShownPictures(body.pictures, body.text)

        is ChatBody.Note -> Note(body.note)

        is ChatBody.Person, is ChatBody.Turn -> Unit
    }
}

@Composable
private fun TurnFoot(end: ChatEnd, words: String?) {
    val colors = KodosiTheme.colors
    Row(verticalAlignment = Alignment.CenterVertically) {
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
        if (end.ms > 0) {
            Text(
                stringResource(R.string.chat_worked_for, ChatWords.duration(end.ms)),
                style = KodosiType.caption,
                color = colors.inkFaint
            )
        }
    }
}
