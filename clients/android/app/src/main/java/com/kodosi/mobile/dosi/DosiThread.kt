package com.kodosi.mobile.dosi

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.canvas.rememberSessionLinks
import com.kodosi.mobile.chat.ChatWords
import com.kodosi.mobile.chat.WorkingLabel
import com.kodosi.mobile.chat.prose.ChatProse
import com.kodosi.mobile.chat.steps.CanvasResult
import com.kodosi.mobile.chat.steps.Reasoning
import com.kodosi.mobile.chat.thread.ChatFindHit
import com.kodosi.mobile.chat.thread.FileTiles
import com.kodosi.mobile.chat.thread.FromNoteLine
import com.kodosi.mobile.chat.thread.LocalFindPassage
import com.kodosi.mobile.chat.thread.MessageActions
import com.kodosi.mobile.chat.thread.MessageKeys
import com.kodosi.mobile.chat.thread.MineShape
import com.kodosi.mobile.chat.thread.PersonWords
import com.kodosi.mobile.chat.thread.ThreadFind
import com.kodosi.mobile.chat.thread.matchMark
import com.kodosi.mobile.chat.thread.noteOf
import com.kodosi.mobile.people.ReportTarget
import com.kodosi.mobile.sessions.RuntimeSession
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.Elevation
import com.kodosi.mobile.ui.EndFollowing
import com.kodosi.mobile.ui.KodosiTextButton
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.LocalLinkOpener
import com.kodosi.mobile.ui.Radius
import com.kodosi.mobile.ui.SpacedRow
import com.kodosi.mobile.ui.moving
import com.kodosi.mobile.ui.raised

/** What was said and done. [welcome] shows before the first words. */
@Composable
internal fun DosiThread(
    model: AppModel,
    state: DosiState,
    rows: List<DosiRow>,
    find: ThreadFind,
    scroll: LazyListState,
    following: EndFollowing,
    canvas: (RuntimeSession, String?) -> Unit,
    target: (DosiTarget) -> Unit,
    welcome: @Composable () -> Unit
) {
    val keysAt = remember(rows) { state.keysAt(rows) }

    fun openConfirmed(item: DosiItem, displayed: DosiLine.Place) {
        val latest = model.dosi.state.value
        if (latest.canvasShowing(item) != displayed) return
        latest.canvases.singleOrNull { it.id == displayed.session }?.let { canvas(it, displayed.key) }
    }
    LazyColumn(
        state = scroll,
        modifier = Modifier.fillMaxSize().nestedScroll(following),
        contentPadding = PaddingValues(start = 16.dp, top = 16.dp, end = 16.dp, bottom = 1.dp),
        verticalArrangement = Arrangement.spacedBy(14.dp)
    ) {
        if (state.earlier) {
            item(key = "earlier") {
                KodosiTextButton(stringResource(R.string.load_older)) { model.act { model.dosi.earlier() } }
            }
        }
        if (state.snapshot != null && state.items.isEmpty()) {
            item(key = "empty") {
                Box(Modifier.fillParentMaxSize().moving(this), Alignment.Center) { welcome() }
            }
        }
        itemsIndexed(rows, key = { _, row -> row.key }) { index, row ->
            val hit = find.hit(index)
            val there = state.canvases.find { it.id == row.canvas }
            val links = rememberSessionLinks(model, there, row.items.firstOrNull()?.computer) { key ->
                there?.let { canvas(it, key) }
            }
            CompositionLocalProvider(LocalLinkOpener provides links) {
                Column(Modifier.moving(this).matchMark(hit != null)) {
                    CompositionLocalProvider(LocalFindPassage provides find.passage(hit != null)) {
                        DosiRowView(
                            model,
                            state,
                            row,
                            hit,
                            keys = row.key == keysAt,
                            hold = { following.on = false },
                            onCanvas = ::openConfirmed,
                            target
                        )
                    }
                }
            }
        }
        if (state.status.pending) {
            item(key = "thinking") {
                WorkingLabel(stringResource(R.string.thinking), Modifier.moving(this))
            }
        }
        if (state.status.workingOn != null) {
            item(key = "away") {
                SpacedRow(7.dp, Modifier.moving(this).padding(start = 30.dp)) {
                    AppIcon(AppSymbol.PLACE_MACHINES, Modifier.size(12.dp), tint = KodosiTheme.colors.inkFaint)
                    Text(state.status.line, style = KodosiType.caption, color = KodosiTheme.colors.inkFaint)
                }
            }
        }
        item(key = "tail") { Spacer(Modifier.height(1.dp)) }
    }
}

/** One row of the thread, under the head of its turn and over the message that waits for a computer. */
@Composable
private fun DosiRowView(
    model: AppModel,
    state: DosiState,
    row: DosiRow,
    hit: ChatFindHit?,
    keys: Boolean,
    hold: () -> Unit,
    onCanvas: (DosiItem, DosiLine.Place) -> Unit,
    target: (DosiTarget) -> Unit
) {
    val said = (row as? DosiRow.One)?.item?.body as? DosiBody.Person
    val first = row.items.firstOrNull()
    if (row.startsTurn && said == null && first != null) {
        TurnHead(if (first.turn == state.status.turn) state.mood() else DosiMood.RESTING, first.at)
    }
    Box(if (said != null) Modifier else Modifier.padding(start = 30.dp)) {
        when (row) {
            is DosiRow.File -> ShownFile(row, hold, reveal = hit != null) { onCanvas(row.items.first(), row.shown) }

            is DosiRow.Work -> DosiWork(
                model,
                row,
                findTarget = hit?.targetId,
                hold = hold,
                // A web page whose browser is gone opens as a link.
                open = { item ->
                    val shown = state.canvasShowing(item)
                    if (shown != null) onCanvas(item, shown) else (item.body as? DosiBody.Tool)?.target?.let(target)
                },
                onCanvas = { state.canvasShowing(it) != null },
                openTarget = target
            )

            is DosiRow.Foot -> if (keys) (row.item.body as? DosiBody.Text)?.let { MessageKeys(it.text) }

            is DosiRow.One -> {
                val reveal = if (said == null) hit != null else hit?.targetId == noteOf(row.item.id)
                DosiItemView(model, row.item, keys, reveal, hold)
            }
        }
    }
    row.items.forEach { item ->
        val ask = state.snapshot?.asks?.firstOrNull { it.item == item.id }
        if (ask != null) WaitingMessage(ask.cancellation) { model.dosi.takeBack(item.id) }
    }
}

/** A file that Dosi put on the canvas. */
@Composable
private fun ShownFile(row: DosiRow.File, hold: () -> Unit, reveal: Boolean, open: () -> Unit) {
    val name = row.shown.name ?: return
    val outputs = remember(row.items) {
        row.items.mapNotNull { (it.body as? DosiBody.Tool)?.output?.takeIf(String::isNotBlank) }
    }
    CanvasResult(name, true, outputs, hold, reveal = reveal, open)
}

/** Under a message that no computer took yet. [cancellation] says why it did not go, if it cannot any more. */
@Composable
private fun WaitingMessage(cancellation: String?, takeBack: () -> Unit) = Row(
    Modifier.fillMaxWidth(),
    horizontalArrangement = Arrangement.End,
    verticalAlignment = Alignment.CenterVertically
) {
    Text(
        cancellation ?: stringResource(R.string.queued_message),
        style = KodosiType.footnote,
        color = KodosiTheme.colors.inkMuted,
        modifier = Modifier.weight(1f, fill = false)
    )
    if (cancellation == null) KodosiTextButton(stringResource(R.string.take_back)) { takeBack() }
}

@Composable
private fun TurnHead(mood: DosiMood, at: Long) {
    val colors = KodosiTheme.colors
    SpacedRow(8.dp, Modifier.padding(bottom = 6.dp)) {
        DosiFace(mood, 22.dp, still = true)
        Text(stringResource(R.string.dosi), style = KodosiType.caption, color = colors.inkMuted)
        if (at > 0) Text(ChatWords.time(at), style = KodosiType.caption, color = colors.inkFaint)
    }
}

@Composable
private fun DosiItemView(model: AppModel, item: DosiItem, showKeys: Boolean, reveal: Boolean, hold: () -> Unit) {
    val colors = KodosiTheme.colors
    val writing = if (item.body.live) model.dosi.writing(item.id) else null
    when (val body = item.body) {
        is DosiBody.Person -> Box(Modifier.fillMaxWidth().padding(start = 48.dp), Alignment.CenterEnd) {
            MessageActions(body.text, hold) {
                Column(
                    Modifier.raised(colors, MineShape, fill = colors.lifted)
                        .padding(horizontal = 12.dp, vertical = 8.dp),
                    verticalArrangement = Arrangement.spacedBy(4.dp)
                ) {
                    if (body.attachments.isNotEmpty()) FileTiles(body.attachments, colors.lifted)
                    if (body.text.isNotEmpty()) PersonWords(body.text, emptyList(), colors.lifted)
                    body.fromNote?.let { FromNoteLine(item.id, it, reveal, hold) }
                }
            }
        }

        is DosiBody.Text -> Column {
            MessageActions(body.text, hold, live = body.live, report = ReportTarget.Dosi(body.text)) {
                ChatProse(body.text, body.live, writing = writing)
            }
            if (showKeys && body.text.isNotEmpty()) MessageKeys(body.text)
        }

        is DosiBody.Notice -> DosiNoticeView(body)

        is DosiBody.Reasoning ->
            Reasoning(item.id, body.text, body.live, hold, body.seconds, reveal = reveal, writing = writing)

        is DosiBody.Question -> Column(
            Modifier.fillMaxWidth()
                .raised(colors, RoundedCornerShape(Radius.lg), elevation = Elevation.LIFTED)
                .padding(horizontal = 12.dp, vertical = 11.dp),
            verticalArrangement = Arrangement.spacedBy(9.dp)
        ) { DosiQuestion(model, item, body) }

        is DosiBody.Tool -> Unit
    }
}
