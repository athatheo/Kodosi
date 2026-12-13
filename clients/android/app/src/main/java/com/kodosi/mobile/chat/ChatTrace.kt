package com.kodosi.mobile.chat

import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.style.LineHeightStyle
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.R
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.LocalLinkOpener
import com.kodosi.mobile.ui.SelectableWords
import java.net.URI

@Composable
internal fun Reasoning(
    id: String,
    text: String,
    live: Boolean,
    hold: () -> Unit,
    seconds: Long? = null,
    reveal: Boolean = false,
    writing: ChatWriting? = null
) {
    val colors = KodosiTheme.colors
    var userOpen by rememberSaveable(id) { mutableStateOf<Boolean?>(null) }
    LaunchedEffect(reveal) { if (reveal) userOpen = true }
    val open = userOpen ?: live
    Column {
        Row(
            Modifier.toggleable(value = open, role = Role.Button) {
                hold()
                userOpen = !open
            }.heightIn(min = 48.dp),
            horizontalArrangement = Arrangement.spacedBy(7.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            AppIcon(
                AppSymbol.DISCLOSURE,
                Modifier.size(10.dp).graphicsLayer { rotationZ = if (open) 90f else 0f },
                tint = colors.inkFaint
            )
            val label = stringResource(if (live) R.string.thinking else R.string.chat_thought)
            Text(
                if (!live && seconds != null) "$label ${ChatWords.duration(seconds * 1000)}" else label,
                style = KodosiType.footnote,
                color = colors.inkFaint
            )
        }
        if (open && text.isNotEmpty()) Thought(text, live, writing)
    }
}

@Composable
private fun Thought(text: String, live: Boolean, writing: ChatWriting?) {
    val colors = KodosiTheme.colors
    val words = when {
        writing == null -> text
        colors.paper -> stepped(writing).text
        else -> writing.text
    }
    val paragraphs = remember(words) { words.split(PARAGRAPH_START) }
    val type = KodosiType.footnote
    val first = remember(type) { type.trimming(LineHeightStyle.Trim.FirstLineTop) }
    val inner = remember(type) { type.trimming(LineHeightStyle.Trim.None) }
    val last = remember(type) { type.trimming(LineHeightStyle.Trim.LastLineBottom) }
    val scroll = rememberScrollState()
    LaunchedEffect(scroll, live) {
        if (!live) return@LaunchedEffect
        var end = scroll.maxValue
        snapshotFlow { scroll.maxValue }.collect { grown ->
            if (end - scroll.value <= 48) scroll.scrollTo(grown)
            end = grown
        }
    }
    Box(
        Modifier.fillMaxWidth()
            .heightIn(max = 160.dp)
            .clip(RoundedCornerShape(8.dp))
            .background(colors.well)
            .verticalScroll(scroll)
            .padding(10.dp)
    ) {
        SelectionContainer {
            Column {
                paragraphs.forEachIndexed { index, paragraph ->
                    ThoughtWords(
                        paragraph,
                        when {
                            paragraphs.size == 1 -> type
                            index == 0 -> first
                            index == paragraphs.lastIndex -> last
                            else -> inner
                        }
                    )
                }
            }
        }
    }
}

@Composable
private fun ThoughtWords(words: String, style: TextStyle) {
    val colors = KodosiTheme.colors
    val links = LocalLinkOpener.current
    val shown = remember(words, colors, links) {
        buildAnnotatedString { PersonRuns.of(words).forEach { appendRun(it, colors, links) } }
    }
    Text(shown, Modifier.graphicsLayer(), style = style, color = colors.inkMuted)
}

private val PARAGRAPH_START = Regex("\n(?=[^\n])")

private fun TextStyle.trimming(trim: LineHeightStyle.Trim) =
    copy(lineHeightStyle = LineHeightStyle(LineHeightStyle.Alignment.Proportional, trim))

@Composable
internal fun CanvasResult(
    name: String,
    available: Boolean,
    outputs: List<String> = emptyList(),
    hold: () -> Unit = {},
    reveal: Boolean = false,
    open: () -> Unit
) {
    val colors = KodosiTheme.colors
    var expanded by rememberSaveable { mutableStateOf(false) }
    LaunchedEffect(reveal) { if (reveal && outputs.isNotEmpty()) expanded = true }
    Column {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            Row(
                Modifier.weight(1f, fill = false).heightIn(min = 48.dp)
                    .then(if (available) Modifier.clickable(role = Role.Button, onClick = open) else Modifier),
                horizontalArrangement = Arrangement.spacedBy(7.dp),
                verticalAlignment = Alignment.CenterVertically
            ) {
                Image(
                    painterResource(R.drawable.kodosi_mark),
                    contentDescription = null,
                    modifier = Modifier.size(16.dp)
                )
                Text(
                    name,
                    modifier = Modifier.weight(1f, fill = false),
                    style = KodosiType.footnote,
                    color = if (available) colors.ink else colors.inkMuted,
                    maxLines = 1,
                    overflow = TextOverflow.MiddleEllipsis
                )
                if (available) AppIcon(AppSymbol.OPEN, Modifier.size(11.dp), tint = colors.inkMuted)
            }
            if (outputs.isNotEmpty()) {
                val action = stringResource(if (expanded) R.string.chat_hide_output else R.string.chat_show_output)
                Box(
                    Modifier.heightIn(min = 48.dp).toggleable(value = expanded, role = Role.Button) {
                        hold()
                        expanded = it
                    }.padding(horizontal = 8.dp).semantics { contentDescription = action },
                    contentAlignment = Alignment.Center
                ) {
                    Text(
                        stringResource(if (expanded) R.string.chat_hide else R.string.chat_details),
                        style = KodosiType.caption,
                        color = colors.inkFaint
                    )
                }
            }
        }
        if (expanded) outputs.forEach { SelectableWords(it) }
    }
}

@Composable
internal fun Sources(id: String, sources: List<ChatSource>, hold: () -> Unit = {}, reveal: Boolean = false) {
    if (sources.isEmpty()) return
    val colors = KodosiTheme.colors
    val links = LocalLinkOpener.current
    var open by rememberSaveable(id) { mutableStateOf(false) }
    LaunchedEffect(reveal) { if (reveal) open = true }
    Column {
        Row(
            Modifier.toggleable(value = open, role = Role.Button) {
                hold()
                open = !open
            }.heightIn(min = 48.dp),
            horizontalArrangement = Arrangement.spacedBy(6.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            AppIcon(AppSymbol.WEB, Modifier.size(12.dp), tint = colors.inkFaint)
            Text(
                pluralStringResource(R.plurals.chat_references, sources.size, sources.size),
                style = KodosiType.footnote,
                color = colors.inkFaint
            )
            AppIcon(
                AppSymbol.DISCLOSURE,
                Modifier.size(9.dp).graphicsLayer { rotationZ = if (open) 90f else 0f },
                tint = colors.inkFaint
            )
        }
        if (open) {
            val hairline = colors.hairline
            Column(
                Modifier.fillMaxWidth()
                    .drawBehind {
                        drawLine(hairline, Offset(4.dp.toPx(), 0f), Offset(4.dp.toPx(), size.height), 1.dp.toPx())
                    }
                    .padding(start = 14.dp)
            ) {
                for (source in sources) {
                    val web = source.url.startsWith("https://", true) || source.url.startsWith("http://", true)
                    val host = runCatching { URI(source.url).host?.removePrefix("www.").orEmpty() }.getOrDefault("")
                    Row(
                        Modifier.fillMaxWidth().clickable(enabled = web, role = Role.Button) { links.open(source.url) }
                            .heightIn(min = 44.dp),
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        Text(
                            source.label.ifBlank { source.url },
                            style = KodosiType.footnote,
                            color = if (web) colors.ink else colors.inkMuted,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                            modifier = Modifier.weight(1f)
                        )
                        if (host.isNotEmpty()) {
                            Spacer(Modifier.width(8.dp))
                            Text(host, style = ChatType.monoCaption, color = colors.inkFaint, maxLines = 1)
                        }
                    }
                }
            }
        }
    }
}
