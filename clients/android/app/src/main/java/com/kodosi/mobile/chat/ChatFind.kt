package com.kodosi.mobile.chat

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.relocation.BringIntoViewRequester
import androidx.compose.foundation.relocation.bringIntoViewRequester
import androidx.compose.foundation.text.InlineTextContent
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.R
import com.kodosi.mobile.ui.ActionIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.KodosiField
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType

internal class FindPassage(val needle: String) {
    var revealed = false
}

internal val LocalFindPassage = compositionLocalOf<FindPassage?> { null }

@Composable
internal fun PassageText(
    text: AnnotatedString,
    modifier: Modifier,
    style: TextStyle,
    color: Color,
    inlineContent: Map<String, InlineTextContent> = emptyMap(),
    softWrap: Boolean = true,
    textAlign: TextAlign? = null,
    onTextLayout: (TextLayoutResult) -> Unit = {}
) {
    val passage = LocalFindPassage.current
    val start = passage?.let { text.text.indexOf(it.needle, ignoreCase = true) } ?: -1
    var shown = text
    var area = modifier
    var measured = onTextLayout
    if (passage != null && start >= 0) {
        val end = start + passage.needle.length
        val tint = KodosiTheme.colors.accentSoft
        shown = remember(text, start, end, tint) {
            AnnotatedString.Builder(text).apply { addStyle(SpanStyle(background = tint), start, end) }
                .toAnnotatedString()
        }
        val request = remember { BringIntoViewRequester() }
        val margin = with(LocalDensity.current) { 8.dp.toPx() }
        var bounds by remember(passage, text) { mutableStateOf<Rect?>(null) }
        area = area.bringIntoViewRequester(request)
        measured = { layout ->
            onTextLayout(layout)
            bounds = layout.getPathForRange(start, end).getBounds()
        }
        bounds?.let { match ->
            LaunchedEffect(passage, match) {
                if (!passage.revealed) {
                    passage.revealed = true
                    request.bringIntoView(match.inflate(margin))
                }
            }
        }
    }
    Text(
        shown,
        area,
        color = color,
        style = style,
        inlineContent = inlineContent,
        softWrap = softWrap,
        textAlign = textAlign,
        onTextLayout = measured
    )
}

@Composable
internal fun Modifier.matchMark(selected: Boolean): Modifier {
    if (!selected) return this
    val ink = KodosiTheme.colors.accentStrong
    return drawBehind {
        val x = -4.dp.toPx()
        drawLine(ink, Offset(x, 0f), Offset(x, size.height), 2.dp.toPx())
    }
}

internal data class ChatFindHit(val entryIndex: Int, val targetId: String, val matchesLabel: Boolean = false) {
    fun matches(query: String, writings: (String) -> ChatWriting?): Boolean =
        matchesLabel || writings(targetId)?.text?.contains(query, ignoreCase = true) != false
}

internal fun ChatRow.findHits(index: Int, query: String, includeLive: Boolean = false): List<ChatFindHit> {
    fun one() = listOf(ChatFindHit(index, id))
    fun String.has(live: Boolean = false) = (includeLive && live) || contains(query, ignoreCase = true)
    fun ChatTool.matches(): Boolean = name.has() || target.has() || when (val d = detail) {
        is ChatToolDetail.Command -> d.command.has() || d.output.has()

        is ChatToolDetail.Change -> if (d.files.isEmpty()) {
            d.path.has() || d.lines.any { it.text.has() }
        } else {
            d.files.any { it.path.has() || it.lines.any { line -> line.text.has() } }
        }

        is ChatToolDetail.Mcp -> listOf(d.server, d.tool, d.input, d.output, d.error).any { it.has() }

        is ChatToolDetail.Agent -> d.name.has() || d.said.has() || d.doing?.target?.has() == true ||
            d.children.any { it.name.has() || it.model.has() || it.text.has() }

        is ChatToolDetail.Output -> d.text.has()

        is ChatToolDetail.Plan -> d.text.has()

        is ChatToolDetail.Question -> d.questions.any { it.question.has() } || d.answers.any { it.has() }

        null -> false
    }
    return when (val row = kind) {
        is ChatRow.Kind.Person ->
            if (row.text.has() || row.by?.name?.has() == true ||
                row.files.any { it.name.has() } ||
                row.relay?.let {
                    listOf(it.person, it.agentLabel, it.session, it.project).any { s -> s.has() }
                } == true
            ) {
                one()
            } else {
                emptyList()
            }

        is ChatRow.Kind.Answer -> if (row.text.has(row.live)) one() else emptyList()

        is ChatRow.Kind.Plan -> if (row.text.has(row.live)) one() else emptyList()

        is ChatRow.Kind.Pictures -> if (row.text.has()) one() else emptyList()

        is ChatRow.Kind.Reasoning -> if (row.text.has(row.live)) one() else emptyList()

        is ChatRow.Kind.CanvasFile -> if (row.name.has()) one() else emptyList()

        is ChatRow.Kind.Sources -> if (row.sources.any { it.label.has() || it.url.has() }) one() else emptyList()

        is ChatRow.Kind.Work -> row.items.mapNotNull { item ->
            when (val body = item.body) {
                is ChatBody.Tool -> {
                    val tool = body.tool
                    if (includeLive && tool.liveText != null) {
                        val command = (tool.detail as? ChatToolDetail.Command)?.command
                        ChatFindHit(index, item.id, tool.name.has() || tool.target.has() || command?.has() == true)
                    } else if (tool.matches()) {
                        ChatFindHit(index, item.id)
                    } else {
                        null
                    }
                }

                is ChatBody.Reasoning -> if (body.text.has(body.live)) ChatFindHit(index, item.id) else null

                else -> null
            }
        }

        is ChatRow.Kind.Note -> when (val note = row.note) {
            is ChatNote.Recap -> if (note.text.has()) one() else emptyList()
            is ChatNote.Failed -> if (note.text.has() || note.error.has()) one() else emptyList()
            else -> emptyList()
        }

        is ChatRow.Kind.Ended -> emptyList()
    }
}

internal fun List<ChatFindHit>.matchIndex(target: String?, previous: Int): Int {
    if (isEmpty()) return -1
    val index = previous.coerceIn(indices)
    if (target == null || this[index].targetId == target) return index
    return indexOfFirst { it.targetId == target }.takeIf { it >= 0 } ?: index
}

internal class ChatFindSelection(val hits: List<ChatFindHit>, val index: Int, val move: (Int) -> Unit) {
    val hit get() = hits.getOrNull(index)
}

@Composable
internal fun rememberChatFind(needle: String, hits: List<ChatFindHit>): ChatFindSelection {
    var target by rememberSaveable(needle) { mutableStateOf(hits.firstOrNull()?.targetId) }
    var position by rememberSaveable(needle) { mutableIntStateOf(if (hits.isEmpty()) -1 else 0) }
    val index = hits.matchIndex(target, position)
    fun select(index: Int) {
        position = index
        target = hits.getOrNull(index)?.targetId
    }
    if (position != index || target != hits.getOrNull(index)?.targetId) {
        SideEffect { select(index) }
    }
    return ChatFindSelection(hits, index) { step ->
        if (hits.isNotEmpty()) select((index + step).mod(hits.size))
    }
}

@Composable
internal fun ChatFind(query: TextFieldState, selection: ChatFindSelection, close: () -> Unit) {
    val count = selection.hits.size
    val match = selection.index + 1
    val move = selection.move
    val focus = remember { FocusRequester() }
    BackHandler(onBack = close)
    Row(Modifier.fillMaxWidth().padding(horizontal = 8.dp), verticalAlignment = Alignment.CenterVertically) {
        KodosiField(
            query,
            Modifier.weight(1f).focusRequester(focus),
            placeholder = stringResource(R.string.chat_find),
            lineLimits = TextFieldLineLimits.SingleLine,
            compact = true,
            keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
            onKeyboardAction = { move(1) }
        )
        if (query.text.isNotBlank()) {
            Text(
                "$match/$count",
                Modifier.padding(start = 4.dp),
                style = KodosiType.caption,
                color = KodosiTheme.colors.inkMuted
            )
        }
        ActionIcon(AppSymbol.ARROW_UP, R.string.chat_previous_match, { move(-1) }, enabled = count > 1)
        ActionIcon(AppSymbol.ARROW_DOWN, R.string.chat_next_match, { move(1) }, enabled = count > 1)
        ActionIcon(AppSymbol.CLOSE, R.string.close, close)
    }
    LaunchedEffect(Unit) { focus.requestFocus() }
}
