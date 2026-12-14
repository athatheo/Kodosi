package com.kodosi.mobile.chat

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.wrapContentSize
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.InlineTextContent
import androidx.compose.foundation.text.appendInlineContent
import androidx.compose.foundation.text.selection.DisableSelection
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.snapshots.Snapshot
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.Placeholder
import androidx.compose.ui.text.PlaceholderVerticalAlign
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp
import com.kodosi.mobile.R
import com.kodosi.mobile.runtime.NativeRuntime
import com.kodosi.mobile.runtime.RuntimeJson
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.KodosiColors
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.LinkOpener
import com.kodosi.mobile.ui.LocalLinkOpener
import com.kodosi.mobile.ui.Radius
import com.kodosi.mobile.ui.linkTo
import java.net.URI
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.conflate
import kotlinx.coroutines.withContext
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.SerializationException
import kotlinx.serialization.decodeFromString

@Immutable
@Serializable
internal data class ProseBlock(
    val kind: Kind,
    val lists: List<Int> = emptyList(),
    val quote: Int = 0,
    val mark: Mark? = null,
    val number: Long = 0,
    val level: Int = 0,
    val runs: List<ProseRun> = emptyList(),
    val language: String = "",
    val text: String = "",
    val sides: List<Side> = emptyList(),
    val header: List<List<ProseRun>> = emptyList(),
    val rows: List<List<List<ProseRun>>> = emptyList()
) {
    @Serializable
    enum class Kind {
        @SerialName("text")
        TEXT,

        @SerialName("heading")
        HEADING,

        @SerialName("code")
        CODE,

        @SerialName("table")
        TABLE,

        @SerialName("rule")
        RULE
    }

    @Serializable
    enum class Mark {
        @SerialName("bullet")
        BULLET,

        @SerialName("number")
        NUMBER,

        @SerialName("done")
        DONE,

        @SerialName("todo")
        TODO
    }

    @Serializable
    enum class Side {
        @SerialName("start")
        START,

        @SerialName("center")
        CENTER,

        @SerialName("end")
        END
    }

    fun continues(before: ProseBlock): Boolean {
        val list = lists.firstOrNull() ?: return false
        val listBefore = before.lists.firstOrNull() ?: return false
        return (list > 0) == (listBefore > 0)
    }

    companion object {
        fun of(text: String, folder: String?, shown: List<String> = emptyList()): List<ProseBlock> {
            val json = NativeRuntime.prose(
                text.encodeToByteArray(),
                (folder ?: "").encodeToByteArray(),
                shown.joinToString("\n").encodeToByteArray()
            ) ?: return emptyList()
            return try {
                RuntimeJson.decodeFromString<List<ProseBlock>>(json.decodeToString())
            } catch (_: SerializationException) {
                emptyList()
            }
        }

        fun written(text: ByteArray, folder: String?, shown: List<String>, drawn: Int): ProseWritten? {
            val json = NativeRuntime.proseWritten(
                text,
                (folder ?: "").encodeToByteArray(),
                shown.joinToString("\n").encodeToByteArray(),
                drawn
            ) ?: return null
            return try {
                RuntimeJson.decodeFromString<ProseWritten>(json.decodeToString())
            } catch (_: SerializationException) {
                null
            }
        }
    }
}

@Serializable
internal data class ProseWritten(val blocks: List<ProseBlock>, val settled: Int, val from: Int, val drawn: Int)

private class GrowingProse(private val folder: String?, private val shown: List<String>) {
    private var blocks = emptyList<ProseBlock>()
    private var settled = 0
    private var unread = ByteArray(0)
    private var taken = 0
    private var drawn = 0
    private var rewritten = 0

    fun read(version: ChatWriting.Version): List<ProseBlock> {
        val (text, rewritten) = version
        if (rewritten != this.rewritten || text.length < taken) {
            this.rewritten = rewritten
            blocks = emptyList()
            settled = 0
            unread = ByteArray(0)
            taken = 0
            drawn = 0
        }
        if (text.length == taken) return blocks
        val more = text.encodeToByteArray(startIndex = taken)
        unread = if (unread.isEmpty()) more else unread + more
        taken = text.length
        val written = ProseBlock.written(unread, folder, shown, drawn) ?: return blocks
        blocks = blocks.subList(0, settled) + written.blocks
        settled += written.settled
        if (written.from > 0) unread = unread.copyOfRange(written.from, unread.size)
        drawn = written.drawn
        return blocks
    }
}

@Immutable
@Serializable
internal data class ProseRun(
    val text: String,
    val strong: Boolean = false,
    val emphasis: Boolean = false,
    val code: Boolean = false,
    val struck: Boolean = false,
    val link: String? = null,
    val file: String? = null,
    val mention: Int? = null
) {
    companion object {
        fun of(text: String, names: List<List<String>> = emptyList()): List<ProseRun> {
            val json = NativeRuntime.proseInline(
                text.encodeToByteArray(),
                RuntimeJson.encodeToString(names).encodeToByteArray()
            )
            return try {
                json?.let { RuntimeJson.decodeFromString<List<ProseRun>>(it.decodeToString()) }
            } catch (_: SerializationException) {
                null
            } ?: listOf(ProseRun(text))
        }
    }
}

internal object ProseBlocks {
    private const val ROOM = 1 shl 22
    private const val BLOCK = 128

    private class Kept(val blocks: List<ProseBlock>, val cost: Int)

    private val read = LinkedHashMap<Triple<String, String?, List<String>>, Kept>(16, 0.75f, true)
    private var spent = 0

    fun cached(text: String, folder: String?, shown: List<String>): List<ProseBlock>? =
        synchronized(read) { read[Triple(text, folder, shown)]?.blocks }

    fun remember(text: String, folder: String?, shown: List<String>, blocks: List<ProseBlock>) {
        val key = Triple(text, folder, shown)
        val cost = text.length + (folder?.length ?: 0) + shown.sumOf { it.length } + BLOCK * blocks.size
        if (cost > ROOM) return
        synchronized(read) {
            read.put(key, Kept(blocks, cost))?.let { spent -= it.cost }
            spent += cost
            val eldest = read.values.iterator()
            while (spent > ROOM) {
                spent -= eldest.next().cost
                eldest.remove()
            }
        }
    }

    fun of(text: String, folder: String?, shown: List<String> = emptyList()): List<ProseBlock> {
        cached(text, folder, shown)?.let { return it }
        val blocks = ProseBlock.of(text, folder, shown)
        remember(text, folder, shown, blocks)
        return blocks
    }
}

internal object PersonRuns {
    private const val ROOM = 1 shl 21
    private const val RUN = 64

    private class Kept(val runs: List<ProseRun>, val cost: Int)

    private val read = LinkedHashMap<Pair<String, List<List<String>>>, Kept>(16, 0.75f, true)
    private var spent = 0

    fun of(text: String, names: List<List<String>> = emptyList()): List<ProseRun> {
        val words = text to names
        synchronized(read) { read[words] }?.let { return it.runs }
        val runs = ProseRun.of(text, names)
        val cost = text.length + names.sumOf { group -> group.sumOf { it.length } } + RUN * runs.size
        if (cost > ROOM) return runs
        synchronized(read) {
            read.put(words, Kept(runs, cost))?.let { spent -= it.cost }
            spent += cost
            val eldest = read.values.iterator()
            while (spent > ROOM) {
                spent -= eldest.next().cost
                eldest.remove()
            }
        }
        return runs
    }
}

internal val List<ProseRun>.plain: String get() = joinToString("") { it.text }

internal val LocalProseFolder = staticCompositionLocalOf<String?> { null }

internal val LocalProseShown = staticCompositionLocalOf<List<String>> { emptyList() }

@Composable
internal fun ChatProse(text: String, live: Boolean, modifier: Modifier = Modifier, writing: ChatWriting? = null) {
    val folder = LocalProseFolder.current
    val shown = LocalProseShown.current
    val paper = KodosiTheme.colors.paper
    val blocks = if (writing != null) {
        val growing = remember(writing, folder, shown) { GrowingProse(folder, shown) }
        // A rewrite and its words must reach the reader on the same refresh.
        val version = if (paper && live) stepped(writing) else writing.version
        val current = growing.read(version)
        if (!live) {
            LaunchedEffect(version, folder, shown) {
                ProseBlocks.remember(version.text, folder, shown, current)
            }
        }
        current
    } else {
        rememberBlocks(if (live && paper) stepped(text) else text, folder, shown)
    }
    Column(modifier) {
        blocks.forEachIndexed { index, block ->
            ProseRow(block, blocks.getOrNull(index - 1), live && index == blocks.lastIndex)
        }
        if (live && blocks.lastOrNull()?.kind != ProseBlock.Kind.TEXT) {
            TypingCursor(Modifier.padding(top = if (blocks.isEmpty()) 0.dp else BlockSpace).size(6.dp, 14.dp))
        }
    }
}

@Composable
private fun stepped(text: String): String {
    val latest = rememberUpdatedState(text)
    return stepped(latest) { latest.value }
}

@Composable
internal fun stepped(writing: ChatWriting): ChatWriting.Version = stepped(writing) { writing.version }

@Composable
private fun <T> stepped(source: Any, read: () -> T): T {
    var shown by remember(source) { mutableStateOf(Snapshot.withoutReadObservation(read)) }
    LaunchedEffect(source) {
        // E-paper only needs the newest text at each refresh. Sleep until an edit when idle.
        snapshotFlow(read).conflate().collect {
            shown = it
            delay(STREAM_STEP_MILLIS)
        }
    }
    return shown
}

private const val STREAM_STEP_MILLIS = 1000L

private const val SYNC_PROSE_LIMIT = 2048

@Composable
private fun rememberBlocks(text: String, folder: String?, shown: List<String>): List<ProseBlock> {
    val words = Triple(text, folder, shown)
    var read by remember {
        val initial = ProseBlocks.cached(text, folder, shown)
            ?: if (text.length <= SYNC_PROSE_LIMIT) ProseBlocks.of(text, folder, shown) else null
        mutableStateOf(
            initial?.let { words to it }
                ?: (null to listOf(ProseBlock(ProseBlock.Kind.TEXT, runs = listOf(ProseRun(text)))))
        )
    }
    LaunchedEffect(words) {
        if (read.first != words) {
            val cached = ProseBlocks.cached(text, folder, shown)
            read = words to (cached ?: withContext(Dispatchers.Default) { ProseBlocks.of(text, folder, shown) })
        }
    }
    return read.second
}

private fun above(block: ProseBlock, before: ProseBlock?): Dp = when {
    before == null -> 0.dp
    block.kind == ProseBlock.Kind.HEADING -> if (block.level < 3) MajorHeadingSpace else MinorHeadingSpace
    before.kind == ProseBlock.Kind.HEADING -> AfterHeadingSpace
    block.continues(before) -> ListItemSpace
    else -> BlockSpace
}

@Composable
private fun ProseRow(block: ProseBlock, before: ProseBlock?, live: Boolean) {
    val colors = KodosiTheme.colors
    val above = above(block, before)
    val words = block.kind == ProseBlock.Kind.TEXT || block.kind == ProseBlock.Kind.HEADING
    Row(
        Modifier.graphicsLayer()
            .quoteBars(block.quote, before?.quote ?: 0, above, colors.hairline)
            .padding(start = QuoteIndent * block.quote, top = above)
    ) {
        val lined = if (words) Modifier.alignByBaseline() else Modifier
        block.lists.forEachIndexed { level, digits ->
            ProseMark(if (level == block.lists.lastIndex) block.mark else null, block.number, digits, level, lined)
        }
        val content = Modifier.weight(1f, fill = false).then(lined)
        when (block.kind) {
            ProseBlock.Kind.TEXT -> ProseText(block.runs, block.quote > 0, live, content)

            ProseBlock.Kind.HEADING -> PassageText(
                rememberRuns(block.runs),
                content.semantics { heading() },
                style = headingType(block.level),
                color = colors.ink
            )

            ProseBlock.Kind.CODE -> ProseCode(block.language, block.text, content)

            ProseBlock.Kind.TABLE -> ProseTableView(block, content)

            ProseBlock.Kind.RULE -> Box(
                content.fillMaxWidth().padding(vertical = RuleSpace).height(1.dp).background(colors.hairline)
            )
        }
    }
}

private fun Modifier.quoteBars(quote: Int, quoteBefore: Int, above: Dp, color: Color): Modifier = if (quote == 0) {
    this
} else {
    drawBehind {
        val bar = QuoteBar.toPx()
        repeat(quote) { level ->
            val start = (QuoteIndent * level).toPx()
            val top = if (quoteBefore > level) 0f else above.toPx()
            drawRoundRect(
                color,
                Offset(if (layoutDirection == LayoutDirection.Rtl) size.width - start - bar else start, top),
                Size(bar, size.height - top),
                CornerRadius(bar / 2)
            )
        }
    }
}

private fun headingType(level: Int): TextStyle = when (level) {
    1 -> KodosiType.title
    2 -> KodosiType.title.copy(fontSize = 20.sp, lineHeight = 25.sp, letterSpacing = (-0.3).sp)
    else -> KodosiType.headline
}

@Composable
private fun ProseMark(mark: ProseBlock.Mark?, number: Long, digits: Int, level: Int, modifier: Modifier) {
    val colors = KodosiTheme.colors
    DisableSelection {
        Box(modifier.padding(end = MarkSpace)) {
            Text(
                "0".repeat(digits.coerceAtLeast(1)) + ".",
                Modifier.alpha(0f).clearAndSetSemantics {},
                style = MarkType
            )
            val sign = Modifier.matchParentSize().wrapContentSize(Alignment.CenterEnd, unbounded = true)
            when (mark) {
                ProseBlock.Mark.BULLET -> Text(
                    if (level % 2 == 0) "•" else "◦",
                    sign.clearAndSetSemantics {},
                    style = MarkType,
                    color = colors.inkFaint
                )

                ProseBlock.Mark.NUMBER -> Text("$number.", sign, style = MarkType, color = colors.inkMuted)

                ProseBlock.Mark.DONE -> AppIcon(
                    AppSymbol.CHECKED_BOX,
                    sign,
                    description = stringResource(R.string.completed),
                    tint = colors.inkMuted,
                    solid = true
                )

                ProseBlock.Mark.TODO -> AppIcon(
                    AppSymbol.BOX,
                    sign,
                    description = stringResource(R.string.not_completed),
                    tint = colors.inkFaint
                )

                null -> Unit
            }
        }
    }
}

@Composable
private fun ProseText(runs: List<ProseRun>, quoted: Boolean, live: Boolean, modifier: Modifier) {
    val colors = KodosiTheme.colors
    val words = rememberRuns(runs)
    val shown = remember(words, live) {
        if (live) {
            buildAnnotatedString {
                append(words)
                append(' ')
                appendInlineContent(CURSOR, "▍")
            }
        } else {
            words
        }
    }
    PassageText(
        shown,
        modifier,
        style = KodosiType.body,
        color = if (quoted) colors.inkMuted else colors.ink,
        inlineContent = if (live) cursor else emptyMap()
    )
}

private const val CURSOR = "cursor"

private val cursor = mapOf(
    CURSOR to InlineTextContent(Placeholder(6.sp, 14.sp, PlaceholderVerticalAlign.TextCenter)) {
        TypingCursor(Modifier.fillMaxSize())
    }
)

@Composable
private fun rememberRuns(runs: List<ProseRun>): AnnotatedString {
    val colors = KodosiTheme.colors
    val links = LocalLinkOpener.current
    return remember(runs, colors, links) { buildAnnotatedString { appendRuns(runs, colors, links) } }
}

@Composable
internal fun rememberLines(text: String): AnnotatedString {
    val blocks = rememberBlocks(text, LocalProseFolder.current, LocalProseShown.current)
    val colors = KodosiTheme.colors
    val links = LocalLinkOpener.current
    return remember(blocks, colors, links) {
        buildAnnotatedString {
            for (block in blocks) {
                val runs = when (block.kind) {
                    ProseBlock.Kind.TEXT, ProseBlock.Kind.HEADING -> block.runs

                    ProseBlock.Kind.CODE -> listOf(ProseRun(block.text, code = true))

                    ProseBlock.Kind.TABLE -> (listOf(block.header) + block.rows).flatMapIndexed { index, row ->
                        val cells = row.flatMapIndexed { at, cell ->
                            if (at == 0) cell else listOf(ProseRun(", ")) + cell
                        }
                        if (index == 0) cells else listOf(ProseRun("\n")) + cells
                    }

                    ProseBlock.Kind.RULE -> emptyList()
                }
                if (runs.all { it.text.isEmpty() }) continue
                if (length > 0) append('\n')
                when (block.mark) {
                    ProseBlock.Mark.NUMBER -> append("${block.number}. ")
                    ProseBlock.Mark.DONE -> append("\u2713 ")
                    ProseBlock.Mark.BULLET, ProseBlock.Mark.TODO -> append("\u2022 ")
                    null -> Unit
                }
                appendRuns(runs, colors, links)
            }
        }
    }
}

private fun AnnotatedString.Builder.appendRuns(runs: List<ProseRun>, colors: KodosiColors, links: LinkOpener) {
    for (run in runs) appendRun(run, colors, links)
}

internal fun AnnotatedString.Builder.appendRun(run: ProseRun, colors: KodosiColors, links: LinkOpener) {
    val start = length
    append(run.text)
    if (run.strong || run.emphasis || run.code || run.struck) {
        addStyle(
            SpanStyle(
                fontWeight = if (run.strong) FontWeight.SemiBold else null,
                fontStyle = if (run.emphasis) FontStyle.Italic else null,
                fontFamily = if (run.code) FontFamily.Monospace else null,
                fontSize = if (run.code) 0.9.em else TextUnit.Unspecified,
                background = if (run.code) colors.ink.copy(alpha = 0.07f) else Color.Unspecified,
                textDecoration = if (run.struck) TextDecoration.LineThrough else null
            ),
            start,
            length
        )
    }
    (run.link ?: run.file?.let(::fileLink))?.let { addLink(linkTo(it, colors, links), start, length) }
}

internal fun fileLink(path: String): String? = when {
    path.startsWith("~/") -> path

    path.startsWith("/") -> URI("file", null, path, null).toString()

    path.length > 2 && path[0].lowercaseChar() in 'a'..'z' && path[1] == ':' && path[2] in "\\/" ->
        URI("file", "", "/" + path.replace('\\', '/'), null).toString()

    else -> null
}

@Composable
private fun ProseCode(language: String, text: String, modifier: Modifier) {
    val colors = KodosiTheme.colors
    CodeWell(modifier.fillMaxWidth(), padding = PaddingValues()) {
        Column {
            DisableSelection {
                Row(
                    Modifier.fillMaxWidth().height(CodeBarHeight).padding(start = CodePadding),
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    Text(
                        language,
                        Modifier.weight(1f),
                        style = ChatType.mono,
                        color = colors.inkFaint,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis
                    )
                    CopyKey(text, 24.dp)
                }
            }
            Box(Modifier.fillMaxWidth().height(Hairline).background(colors.hairline))
            PassageText(
                AnnotatedString(text),
                Modifier.horizontalScroll(rememberScrollState())
                    .padding(horizontal = CodePadding, vertical = CodeLinePadding),
                style = ChatType.mono,
                color = colors.ink,
                softWrap = false
            )
        }
    }
}

private val KodosiColors.band: Color get() = if (isDark) raised else ground

@Composable
private fun ProseTableView(block: ProseBlock, modifier: Modifier) {
    val colors = KodosiTheme.colors
    val rows = remember(block) { listOf(block.header) + block.rows }
    val columns = block.sides.size
    val frame = RoundedCornerShape(Radius.md)
    BoxWithConstraints(modifier) {
        val room = constraints.maxWidth
        Layout(
            content = {
                Box(Modifier.background(colors.band))
                repeat(rows.size - 1) { Box(Modifier.background(colors.hairline)) }
                rows.forEachIndexed { row, cells ->
                    repeat(columns) { column -> TableCell(cells[column], block.sides[column], title = row == 0) }
                }
            },
            modifier = Modifier.horizontalScroll(rememberScrollState())
                .clip(frame)
                .background(colors.surface)
                .border(Hairline, colors.hairline, frame)
        ) { measurables, _ ->
            if (columns == 0) return@Layout layout(0, 0) {}
            val cells = measurables.drop(rows.size).chunked(columns)
            val ideal = List(columns) { column ->
                minOf(WidestColumn.roundToPx(), cells.maxOf { it[column].maxIntrinsicWidth(Constraints.Infinity) })
            }
            val widths = columnWidths(ideal, room, NarrowestColumn.roundToPx(), ScrolledColumn.roundToPx())
            val placed = cells.map { row ->
                row.mapIndexed { column, cell -> cell.measure(Constraints.fixedWidth(widths[column])) }
            }
            val heights = placed.map { row -> row.maxOf { it.height } }
            val width = widths.sum()
            val band = measurables.first().measure(Constraints.fixed(width, heights.first()))
            val line = Hairline.roundToPx().coerceAtLeast(1)
            val lines = measurables.subList(1, rows.size).map { it.measure(Constraints.fixed(width, line)) }
            layout(width, heights.sum()) {
                band.placeRelative(0, 0)
                var y = 0
                placed.forEachIndexed { row, cellsOfRow ->
                    if (row > 0) lines[row - 1].placeRelative(0, y)
                    var x = 0
                    cellsOfRow.forEachIndexed { column, cell ->
                        cell.placeRelative(x, y)
                        x += widths[column]
                    }
                    y += heights[row]
                }
            }
        }
    }
}

private fun columnWidths(ideal: List<Int>, room: Int, narrowest: Int, scrolled: Int): List<Int> {
    if (ideal.sum() <= room) return ideal
    val widths = ideal.toMutableList()
    var left = room
    var waiting = ideal.size
    for (column in ideal.indices.sortedBy { ideal[it] }) {
        widths[column] = minOf(ideal[column], left / waiting)
        left -= widths[column]
        waiting -= 1
    }
    val reads = widths.indices.all { widths[it] >= minOf(ideal[it], narrowest) }
    return if (reads) widths else ideal.map { minOf(it, scrolled) }
}

@Composable
private fun TableCell(runs: List<ProseRun>, side: ProseBlock.Side, title: Boolean) {
    PassageText(
        rememberRuns(runs),
        Modifier.padding(horizontal = CellPadding, vertical = CellLinePadding),
        style = if (title) KodosiType.subhead else CellType,
        color = KodosiTheme.colors.ink,
        textAlign = when (side) {
            ProseBlock.Side.START -> TextAlign.Start
            ProseBlock.Side.CENTER -> TextAlign.Center
            ProseBlock.Side.END -> TextAlign.End
        }
    )
}

private val MarkType = KodosiType.body.copy(fontFeatureSettings = "tnum")
private val CellType = KodosiType.subhead.copy(fontWeight = FontWeight.Normal)

private val MajorHeadingSpace = 18.dp
private val MinorHeadingSpace = 14.dp
private val AfterHeadingSpace = 6.dp
private val ListItemSpace = 5.dp
private val BlockSpace = 10.dp
private val MarkSpace = 6.dp
private val QuoteIndent = 14.dp
private val QuoteBar = 2.dp
private val RuleSpace = 4.dp
private val Hairline = 0.5.dp
private val CodeBarHeight = 32.dp
private val CodePadding = 10.dp
private val CodeLinePadding = 9.dp
private val CellPadding = 10.dp
private val CellLinePadding = 6.dp
private val WidestColumn = 420.dp
private val NarrowestColumn = 96.dp
private val ScrolledColumn = 240.dp
