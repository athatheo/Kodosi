package com.kodosi.mobile.chat

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.MutableTransitionState
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.R
import com.kodosi.mobile.sessions.StatusForm
import com.kodosi.mobile.sessions.lastName
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.KodosiField
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.StatusSign
import com.kodosi.mobile.ui.Unfolding
import com.kodosi.mobile.ui.fade
import com.kodosi.mobile.ui.raised
import com.kodosi.mobile.ui.snappy

private const val SHOWN_CHANGE_LINES = 40
private const val FILE_BATCH_THRESHOLD = 4

private enum class WorkMark(val sign: StatusForm?) {
    DONE(null),
    QUIET(null),
    FAILED(StatusForm.FAILED),
    ASKING(StatusForm.QUESTION)
}

internal data class ChangedFileEntry(
    val id: String,
    val path: String,
    val displayPath: String,
    val added: Int,
    val removed: Int,
    val lines: List<ChangeLine>
) {
    val topDir: String
        get() {
            val trimmed = displayPath.removePrefix("/")
            val slash = trimmed.indexOf('/')
            return if (slash >= 0) trimmed.substring(0, slash + 1) else ""
        }

    val fileName: String get() = lastName(displayPath)

    companion object {
        fun relative(path: String, folder: String?): String {
            if (folder.isNullOrEmpty()) return path
            val prefix = if (folder.endsWith('/')) folder else "$folder/"
            return if (path.startsWith(prefix)) path.removePrefix(prefix) else path
        }
    }
}

internal sealed interface TrailRailEntry {
    val key: String

    data class Item(val item: ChatItem) : TrailRailEntry {
        override val key: String get() = item.id
    }

    data class FileBatch(override val key: String, val items: List<ChatItem>, val files: List<ChangedFileEntry>) :
        TrailRailEntry {
        val added: Int get() = files.sumOf { it.added }
        val removed: Int get() = files.sumOf { it.removed }
    }
}

internal fun mergeChangedFiles(entries: List<ChangedFileEntry>): List<ChangedFileEntry> {
    val byPath = LinkedHashMap<String, ChangedFileEntry>()
    for (entry in entries) {
        val prev = byPath[entry.path]
        byPath[entry.path] = if (prev == null) {
            entry.copy(lines = entry.lines.take(SHOWN_CHANGE_LINES))
        } else {
            val combined = if (prev.lines.size < SHOWN_CHANGE_LINES) {
                prev.lines + entry.lines.take(SHOWN_CHANGE_LINES - prev.lines.size)
            } else {
                prev.lines
            }
            prev.copy(
                added = prev.added + entry.added,
                removed = prev.removed + entry.removed,
                lines = combined
            )
        }
    }
    return byPath.values.toList()
}

internal fun coalesceRail(items: List<ChatItem>, folder: String? = null): List<TrailRailEntry> = buildList {
    val pendingItems = mutableListOf<ChatItem>()
    val pendingFiles = mutableListOf<ChangedFileEntry>()
    fun flush() {
        if (pendingItems.isEmpty()) return
        if (pendingFiles.size >= FILE_BATCH_THRESHOLD) {
            add(
                TrailRailEntry.FileBatch(
                    key = "files.${pendingItems.first().id}",
                    items = pendingItems.toList(),
                    files = mergeChangedFiles(pendingFiles)
                )
            )
        } else {
            pendingItems.forEach { add(TrailRailEntry.Item(it)) }
        }
        pendingItems.clear()
        pendingFiles.clear()
    }
    for (item in items) {
        val body = item.body
        val tool = (body as? ChatBody.Tool)?.tool
        val change = tool?.detail as? ChatToolDetail.Change
        if (tool != null && tool.state == ChatToolState.DONE && change != null &&
            (tool.kind == ChatToolKind.EDIT || tool.kind == ChatToolKind.WRITE)
        ) {
            pendingItems += item
            if (change.files.isEmpty()) {
                val display = ChangedFileEntry.relative(change.path, folder)
                pendingFiles +=
                    ChangedFileEntry(item.id, change.path, display, change.added, change.removed, change.lines)
            } else {
                change.files.forEachIndexed { index, file ->
                    val display = ChangedFileEntry.relative(file.path, folder)
                    pendingFiles +=
                        ChangedFileEntry(
                            "${item.id}.$index",
                            file.path,
                            display,
                            file.added,
                            file.removed,
                            file.lines
                        )
                }
            }
        } else {
            flush()
            if (tool == null) continue
            add(TrailRailEntry.Item(item))
        }
    }
    flush()
}

private fun changedFilesIn(items: List<ChatItem>, folder: String?): List<ChangedFileEntry> = mergeChangedFiles(
    items.flatMap { item ->
        val tool = (item.body as? ChatBody.Tool)?.tool
        val change = (tool?.detail as? ChatToolDetail.Change)?.takeIf { tool.state == ChatToolState.DONE }
            ?: return@flatMap emptyList()
        if (change.files.isEmpty()) {
            val display = ChangedFileEntry.relative(change.path, folder)
            listOf(ChangedFileEntry(item.id, change.path, display, change.added, change.removed, change.lines))
        } else {
            change.files.mapIndexed { index, file ->
                val display = ChangedFileEntry.relative(file.path, folder)
                ChangedFileEntry("${item.id}.$index", file.path, display, file.added, file.removed, file.lines)
            }
        }
    }
)

private val ChatToolState.mark: WorkMark
    get() = when (this) {
        ChatToolState.DONE -> WorkMark.DONE
        ChatToolState.FAILED -> WorkMark.FAILED
        ChatToolState.ASKING -> WorkMark.ASKING
        else -> WorkMark.QUIET
    }

private val ChatTool.mark: WorkMark
    get() = (detail as? ChatToolDetail.Agent)?.children
        ?.fold(state.mark) { mark, child -> maxOf(mark, child.state.mark) } ?: state.mark

@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun ChatWork(items: List<ChatItem>, ms: Long = 0, findTarget: String? = null, hold: () -> Unit) {
    val colors = KodosiTheme.colors
    val anchorId = items.first().id
    var open by rememberSaveable(anchorId) { mutableStateOf(false) }
    var railOpen by rememberSaveable("$anchorId.rail") { mutableStateOf(false) }
    var thoughtOpen by rememberSaveable("$anchorId.thought") { mutableStateOf(false) }
    var filesOpen by rememberSaveable("$anchorId.files") { mutableStateOf(false) }
    var attention by remember(anchorId) { mutableStateOf<String?>(null) }

    LaunchedEffect(findTarget) {
        val target = findTarget ?: return@LaunchedEffect
        val matched = items.firstOrNull { it.id == target } ?: return@LaunchedEffect
        open = true
        if (matched.body is ChatBody.Reasoning) {
            thoughtOpen = true
        } else {
            railOpen = true
        }
    }

    val folder = LocalProseFolder.current
    val tools = remember(items) { items.tools }
    val reasoning = remember(items) {
        items.mapNotNull { (it.body as? ChatBody.Reasoning)?.text?.takeIf(String::isNotEmpty) }
    }
    val changedFiles = remember(items, folder) { changedFilesIn(items, folder) }
    val railEntries = remember(items, folder) { coalesceRail(items, folder) }
    val failedCount = remember(tools) { tools.count { it.mark == WorkMark.FAILED } }
    val asking = remember(tools) { tools.any { it.mark == WorkMark.ASKING } }
    val decisions = remember(tools) {
        tools.count { (it.detail as? ChatToolDetail.Question)?.answers?.isNotEmpty() == true }
    }
    val helpersCount = remember(tools) { tools.count { it.kind == ChatToolKind.AGENT } }
    val stepCount = tools.size
    val thoughtOnly = tools.isEmpty() && reasoning.isNotEmpty()
    val summary = when {
        asking -> stringResource(R.string.sign_question)

        thoughtOnly -> stringResource(R.string.chat_thought)

        decisions > 0 -> {
            val s = pluralStringResource(R.plurals.chat_steps, stepCount, stepCount)
            val d = pluralStringResource(R.plurals.chat_decisions, decisions, decisions)
            "$s, $d"
        }

        else -> pluralStringResource(R.plurals.chat_steps, stepCount, stepCount)
    }
    val turn by animateFloatAsState(if (open) 90f else 0f, snappy(), label = "steps chevron")
    val action = stringResource(if (open) R.string.chat_hide_steps else R.string.chat_show_steps)

    Column {
        Row(
            Modifier.fillMaxWidth().heightIn(min = 48.dp).clickable(
                remember { MutableInteractionSource() },
                indication = null,
                role = Role.Button,
                onClickLabel = action
            ) {
                hold()
                open = !open
            },
            verticalAlignment = Alignment.CenterVertically
        ) {
            AppIcon(
                AppSymbol.DISCLOSURE,
                Modifier.size(9.dp).graphicsLayer { rotationZ = turn },
                tint = colors.inkFaint
            )
            Spacer(Modifier.width(7.dp))
            if (asking) {
                StatusSign(StatusForm.QUESTION, 11.dp, Modifier.clearAndSetSemantics {})
                Spacer(Modifier.width(6.dp))
            }
            Text(
                summary,
                style = KodosiType.footnote,
                color = if (asking) colors.accent else colors.inkFaint,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f, fill = false)
            )
            if (failedCount > 0) {
                Spacer(Modifier.width(7.dp))
                Box(Modifier.size(6.dp).clip(CircleShape).background(colors.caution))
                Spacer(Modifier.width(5.dp))
                Text(
                    pluralStringResource(R.plurals.chat_count_failed, failedCount, failedCount),
                    style = KodosiType.footnote,
                    color = colors.caution,
                    maxLines = 1
                )
            }
            if (ms >= 1_000L) {
                Spacer(Modifier.width(6.dp))
                Text(
                    ChatWords.duration(ms),
                    style = KodosiType.footnote,
                    color = colors.inkFaint,
                    maxLines = 1
                )
            }
        }

        val hasChips = failedCount > 0 || reasoning.isNotEmpty() || changedFiles.isNotEmpty() || helpersCount > 0
        val showRail = !hasChips || railOpen
        WorkPictures(items, showReferences = !open || !showRail)
        Unfolding(open) {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                if (hasChips && !thoughtOnly) {
                    FlowRow(
                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                        verticalArrangement = Arrangement.spacedBy(6.dp)
                    ) {
                        if (failedCount > 0) {
                            TrailChip(
                                label = pluralStringResource(R.plurals.chat_count_failed, failedCount, failedCount),
                                caution = true,
                                dot = true
                            ) {
                                hold()
                                attention = items.firstOrNull {
                                    (it.body as? ChatBody.Tool)?.tool?.let { t ->
                                        t.mark == WorkMark.FAILED && shows(t)
                                    } ==
                                        true
                                }?.id
                                railOpen = true
                            }
                        }
                        if (reasoning.isNotEmpty()) {
                            TrailChip(label = stringResource(R.string.chat_thought), active = thoughtOpen) {
                                hold()
                                thoughtOpen = !thoughtOpen
                            }
                        }
                        if (changedFiles.isNotEmpty()) {
                            val added = changedFiles.sumOf { it.added }
                            val removed = changedFiles.sumOf { it.removed }
                            val fileLabel = if (changedFiles.size == 1) {
                                changedFiles.first().fileName
                            } else {
                                pluralStringResource(R.plurals.chat_changed_files, changedFiles.size, changedFiles.size)
                                    .replaceFirstChar { it.titlecase() }
                            }
                            TrailChip(
                                label = fileLabel,
                                added = "+$added",
                                removed = "−$removed",
                                active = filesOpen
                            ) {
                                hold()
                                filesOpen = !filesOpen
                            }
                        }
                        if (helpersCount > 0) {
                            TrailChip(
                                label = pluralStringResource(R.plurals.chat_helpers_count, helpersCount, helpersCount)
                            ) {
                                hold()
                                attention =
                                    items.firstOrNull {
                                        (it.body as? ChatBody.Tool)?.tool?.kind == ChatToolKind.AGENT
                                    }?.id
                                railOpen = true
                            }
                        }
                        if (railEntries.isNotEmpty()) {
                            val railTurn by animateFloatAsState(
                                if (railOpen) 90f else 0f,
                                snappy(),
                                label = "rail chevron"
                            )
                            Row(
                                Modifier.heightIn(min = 36.dp)
                                    .clip(RoundedCornerShape(50))
                                    .clickable(role = Role.Button) {
                                        hold()
                                        railOpen = !railOpen
                                    }
                                    .padding(horizontal = 10.dp),
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.spacedBy(4.dp)
                            ) {
                                Text(
                                    if (railOpen) {
                                        stringResource(R.string.chat_hide_steps_short)
                                    } else {
                                        pluralStringResource(R.plurals.chat_all_steps, stepCount, stepCount)
                                    },
                                    style = KodosiType.caption,
                                    color = colors.inkFaint
                                )
                                AppIcon(
                                    AppSymbol.DISCLOSURE,
                                    Modifier.size(8.dp).graphicsLayer { rotationZ = railTurn },
                                    tint = colors.inkFaint
                                )
                            }
                        }
                    }
                }

                if ((thoughtOnly || thoughtOpen) && reasoning.isNotEmpty()) {
                    Box(
                        Modifier.fillMaxWidth()
                            .heightIn(max = 160.dp)
                            .clip(RoundedCornerShape(8.dp))
                            .background(colors.well)
                            .verticalScroll(rememberScrollState())
                            .padding(10.dp)
                    ) {
                        SelectionContainer {
                            Text(reasoning.joinToString("\n\n"), style = KodosiType.footnote, color = colors.inkMuted)
                        }
                    }
                }

                if (filesOpen && changedFiles.isNotEmpty()) {
                    ChangedFilesExplorer(changedFiles, findTarget, hold)
                }

                if (showRail && railEntries.isNotEmpty()) {
                    val hairline = colors.hairline
                    val shown = remember { railEntries.map { it.key }.toSet() }
                    val fading = fade<Float>()
                    val sizing = fade<IntSize>()
                    Column(
                        Modifier.fillMaxWidth()
                            .drawBehind {
                                val top = 24.dp.toPx().coerceAtMost(size.height / 2f)
                                val bottom = (size.height - 24.dp.toPx()).coerceAtLeast(top)
                                if (bottom > top) {
                                    drawLine(
                                        hairline,
                                        Offset(12.dp.toPx(), top),
                                        Offset(12.dp.toPx(), bottom),
                                        1.dp.toPx()
                                    )
                                }
                            }
                            .padding(bottom = 4.dp)
                    ) {
                        railEntries.forEach { entry ->
                            key(entry.key) {
                                AnimatedVisibility(
                                    remember {
                                        MutableTransitionState(entry.key in shown).apply { targetState = true }
                                    },
                                    enter = fadeIn(fading) + expandVertically(sizing)
                                ) {
                                    when (entry) {
                                        is TrailRailEntry.Item -> ChatStepLine(
                                            entry.item,
                                            hold,
                                            showAttention = entry.item.id == attention || entry.item.id == findTarget
                                        )

                                        is TrailRailEntry.FileBatch -> ChatFileBatchLine(
                                            entry,
                                            matchedItem = entry.items.firstOrNull { it.id == findTarget },
                                            hold = hold
                                        )
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

@Composable
internal fun TrailChip(
    label: String,
    active: Boolean = false,
    caution: Boolean = false,
    dot: Boolean = false,
    leading: AppSymbol? = null,
    readyIcon: Boolean = false,
    added: String = "",
    removed: String = "",
    onClick: () -> Unit
) {
    val colors = KodosiTheme.colors
    val shape = RoundedCornerShape(50)
    Row(
        Modifier.heightIn(min = 36.dp)
            .raised(colors, shape, fill = if (active) colors.lifted else colors.raised)
            .clip(shape)
            .clickable(role = Role.Button, onClick = onClick)
            .padding(horizontal = 11.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(5.dp)
    ) {
        if (dot) Box(Modifier.size(6.dp).clip(CircleShape).background(colors.caution))
        if (leading != null) {
            AppIcon(
                leading,
                Modifier.size(11.dp),
                tint = if (readyIcon) colors.ready else colors.inkMuted
            )
        }
        Text(
            label,
            style = KodosiType.caption,
            color = when {
                caution -> colors.caution
                active -> colors.ink
                else -> colors.inkMuted
            },
            maxLines = 1
        )
        if (added.isNotEmpty()) Text(added, style = ChatType.monoCaption, color = colors.ready)
        if (removed.isNotEmpty()) Text(removed, style = ChatType.monoCaption, color = colors.danger)
    }
}

@Composable
private fun ScopeTab(label: String, active: Boolean, onClick: () -> Unit) {
    val colors = KodosiTheme.colors
    val shape = RoundedCornerShape(50)
    Box(
        Modifier.heightIn(min = 32.dp)
            .then(if (active) Modifier.raised(colors, shape, fill = colors.raised) else Modifier)
            .clip(shape)
            .clickable(role = Role.Button, onClick = onClick)
            .padding(horizontal = 10.dp),
        contentAlignment = Alignment.Center
    ) {
        Text(
            label,
            style = KodosiType.caption,
            color = if (active) colors.ink else colors.inkFaint,
            maxLines = 1
        )
    }
}

@Composable
private fun ChatFileBatchLine(batch: TrailRailEntry.FileBatch, matchedItem: ChatItem?, hold: () -> Unit) {
    val colors = KodosiTheme.colors
    var open by rememberSaveable(batch.key) { mutableStateOf(false) }
    val matchedPath = ((matchedItem?.body as? ChatBody.Tool)?.tool?.detail as? ChatToolDetail.Change)?.path
    LaunchedEffect(matchedItem?.id) { if (matchedItem != null) open = true }
    val turn by animateFloatAsState(if (open) 90f else 0f, snappy(), label = "batch chevron")
    Column {
        Row(
            Modifier.fillMaxWidth().heightIn(min = 48.dp).clickable(
                remember { MutableInteractionSource() },
                indication = null,
                role = Role.Button
            ) {
                hold()
                open = !open
            },
            verticalAlignment = Alignment.CenterVertically
        ) {
            RailBadge(AppSymbol.PENCIL, null)
            Spacer(Modifier.width(8.dp))
            Text(
                pluralStringResource(R.plurals.chat_changed_files, batch.files.size, batch.files.size)
                    .replaceFirstChar { it.titlecase() },
                style = KodosiType.footnote,
                color = colors.ink,
                modifier = Modifier.weight(1f)
            )
            Text("+${batch.added}", style = ChatType.monoCaption, color = colors.ready)
            Spacer(Modifier.width(4.dp))
            Text("−${batch.removed}", style = ChatType.monoCaption, color = colors.danger)
            Spacer(Modifier.width(8.dp))
            AppIcon(
                AppSymbol.DISCLOSURE,
                Modifier.size(8.dp).graphicsLayer {
                    rotationZ = turn
                },
                tint = colors.inkFaint
            )
        }
        Unfolding(open) {
            Box(Modifier.padding(start = 32.dp)) { ChangedFilesExplorer(batch.files, matchedPath, hold) }
        }
    }
}

@Composable
private fun ChangedFilesExplorer(files: List<ChangedFileEntry>, findTarget: String?, hold: () -> Unit) {
    val colors = KodosiTheme.colors
    if (files.size == 1) {
        val only = files.first()
        Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                Text(
                    only.displayPath,
                    style = ChatType.monoCaption,
                    color = colors.inkMuted,
                    maxLines = 1,
                    overflow = TextOverflow.MiddleEllipsis,
                    modifier = Modifier.weight(1f, fill = false)
                )
                Text("+${only.added}", style = ChatType.monoCaption, color = colors.ready)
                Text("−${only.removed}", style = ChatType.monoCaption, color = colors.danger)
            }
            ChangeLines(only.lines)
        }
        return
    }
    val filterState = rememberTextFieldState()
    var scope by remember { mutableStateOf("") }
    var openId by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(findTarget) {
        val target = findTarget ?: return@LaunchedEffect
        files.firstOrNull { it.id == target || it.path == target }?.let { openId = it.id }
    }
    val dirs = remember(files) {
        val counts = LinkedHashMap<String, Int>()
        files.forEach { f -> if (f.topDir.isNotEmpty()) counts[f.topDir] = (counts[f.topDir] ?: 0) + 1 }
        counts.entries.take(6).map { it.key to it.value }
    }
    val query = filterState.text.trim().toString()
    val filtered = remember(files, scope, query) {
        files.filter { f ->
            (scope.isEmpty() || f.topDir == scope) &&
                (query.isEmpty() || f.displayPath.contains(query, ignoreCase = true))
        }
    }
    val hairline = colors.hairline
    Column(
        Modifier.fillMaxWidth()
            .drawBehind {
                drawLine(hairline, Offset(2.dp.toPx(), 0f), Offset(2.dp.toPx(), size.height), 1.dp.toPx())
            }
            .padding(start = 12.dp),
        verticalArrangement = Arrangement.spacedBy(6.dp)
    ) {
        if (files.size > 8) {
            KodosiField(
                filterState,
                Modifier.fillMaxWidth(),
                placeholder = pluralStringResource(R.plurals.chat_filter_files, files.size, files.size),
                lineLimits = TextFieldLineLimits.SingleLine,
                compact = true
            )
        }
        if (dirs.size > 1) {
            val trackShape = RoundedCornerShape(50)
            Row(
                Modifier.horizontalScroll(rememberScrollState())
                    .clip(trackShape)
                    .background(colors.well, trackShape)
                    .padding(3.dp),
                horizontalArrangement = Arrangement.spacedBy(2.dp),
                verticalAlignment = Alignment.CenterVertically
            ) {
                ScopeTab(stringResource(R.string.chat_all_files, files.size), active = scope.isEmpty()) { scope = "" }
                dirs.forEach { (dir, count) ->
                    ScopeTab("$dir ($count)", active = scope == dir) { scope = dir }
                }
            }
        }
        LazyColumn(Modifier.fillMaxWidth().heightIn(max = 220.dp)) {
            items(filtered, key = { it.id }) { file ->
                val expanded = openId == file.id
                val rowShape = RoundedCornerShape(6.dp)
                Column {
                    Row(
                        Modifier.fillMaxWidth().heightIn(min = 44.dp)
                            .then(if (expanded) Modifier.raised(colors, rowShape, fill = colors.lifted) else Modifier)
                            .clip(rowShape)
                            .clickable(role = Role.Button) {
                                hold()
                                openId = if (expanded) null else file.id
                            }
                            .padding(horizontal = 8.dp),
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        Text(
                            file.displayPath,
                            style = ChatType.monoCaption,
                            color = colors.ink,
                            maxLines = 1,
                            overflow = TextOverflow.StartEllipsis,
                            modifier = Modifier.weight(1f)
                        )
                        Spacer(Modifier.width(6.dp))
                        Text("+${file.added}", style = ChatType.monoCaption, color = colors.ready)
                        Spacer(Modifier.width(4.dp))
                        Text("−${file.removed}", style = ChatType.monoCaption, color = colors.danger)
                    }
                    if (expanded && file.lines.isNotEmpty()) {
                        ChangeLines(file.lines)
                        Spacer(Modifier.height(4.dp))
                    }
                }
            }
        }
    }
}

@Composable
private fun RailBadge(symbol: AppSymbol, sign: StatusForm?) {
    val colors = KodosiTheme.colors
    val outer = RoundedCornerShape(8.dp)
    val inner = RoundedCornerShape(6.dp)
    Box(
        Modifier.size(24.dp)
            .background(colors.surface, outer),
        contentAlignment = Alignment.Center
    ) {
        Box(
            Modifier.size(20.dp)
                .raised(colors, inner, fill = colors.raised),
            contentAlignment = Alignment.Center
        ) {
            if (sign != null) {
                StatusSign(sign, 10.dp)
            } else {
                AppIcon(symbol, Modifier.size(10.dp), tint = colors.inkMuted)
            }
        }
    }
}

@Composable
private fun ChatStepLine(item: ChatItem, hold: () -> Unit, showAttention: Boolean) {
    val colors = KodosiTheme.colors
    when (val body = item.body) {
        is ChatBody.Tool -> {
            val tool = body.tool
            val details = shows(tool)
            var open by rememberSaveable(item.id) { mutableStateOf(showAttention && details) }
            LaunchedEffect(showAttention) { if (showAttention && details) open = true }
            val turn by animateFloatAsState(if (open) 90f else 0f, snappy(), label = "step chevron")
            Column {
                Row(
                    Modifier.fillMaxWidth().heightIn(min = 48.dp).then(
                        if (details) {
                            Modifier.clickable(
                                remember { MutableInteractionSource() },
                                indication = null,
                                role = Role.Button
                            ) {
                                hold()
                                open = !open
                            }
                        } else {
                            Modifier
                        }
                    ),
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    val sign = tool.mark.sign
                    val isFailed = sign == StatusForm.FAILED
                    RailBadge(ChatWords.symbol(tool.kind), sign)
                    Spacer(Modifier.width(8.dp))
                    Text(
                        ChatWords.step(tool),
                        style = if (ChatWords.monospaced(tool.kind)) ChatType.monoCaption else KodosiType.caption,
                        color = if (tool.state.isOpen || isFailed) colors.ink else colors.inkMuted,
                        maxLines = 1,
                        overflow = TextOverflow.MiddleEllipsis,
                        modifier = Modifier.weight(1f)
                    )
                    Spacer(Modifier.width(6.dp))
                    if (sign == null) StepState(tool.state)
                    if (isFailed) {
                        Spacer(Modifier.width(6.dp))
                        Box(Modifier.size(6.dp).clip(CircleShape).background(colors.caution))
                    }
                    if (details) {
                        Spacer(Modifier.width(8.dp))
                        AppIcon(
                            AppSymbol.DISCLOSURE,
                            Modifier.size(8.dp).graphicsLayer { rotationZ = turn },
                            tint = colors.inkFaint
                        )
                    }
                }
                Unfolding(open) { StepDetail(item.id, tool, Modifier.padding(bottom = 8.dp)) }
            }
        }

        else -> Unit
    }
}

@Composable
private fun StepState(state: ChatToolState) {
    val colors = KodosiTheme.colors
    when (state) {
        ChatToolState.DENIED ->
            Text(stringResource(R.string.chat_denied), style = KodosiType.caption, color = colors.inkFaint)

        ChatToolState.STOPPED ->
            Text(stringResource(R.string.chat_stopped_step), style = KodosiType.caption, color = colors.inkFaint)

        else -> Unit
    }
}

private fun shows(tool: ChatTool): Boolean = tool.detailPictures.isNotEmpty() || when (val detail = tool.detail) {
    is ChatToolDetail.Command -> detail.output.isNotEmpty() || detail.background || detail.command != tool.target
    is ChatToolDetail.Change, is ChatToolDetail.Plan, is ChatToolDetail.Agent, is ChatToolDetail.Mcp -> true
    is ChatToolDetail.Output -> detail.text.isNotEmpty()
    is ChatToolDetail.Question -> detail.questions.isNotEmpty()
    null -> false
}

@Composable
private fun StepDetail(id: String, tool: ChatTool, modifier: Modifier = Modifier) {
    val colors = KodosiTheme.colors
    val writing = if (tool.liveText != null) LocalChatWritings.current(id) else null
    Column(modifier, verticalArrangement = Arrangement.spacedBy(6.dp)) {
        when (val detail = tool.detail) {
            is ChatToolDetail.Command -> {
                val output = when {
                    writing == null -> detail.output
                    colors.paper -> stepped(writing).text
                    else -> writing.text
                }
                if (detail.command != tool.target || output.isNotEmpty()) Printed(detail.command, output)
                if (detail.background) {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        AppIcon(AppSymbol.SYNC, Modifier.size(10.dp), tint = colors.inkFaint)
                        Spacer(Modifier.width(5.dp))
                        Text(
                            stringResource(R.string.chat_in_background),
                            style = KodosiType.caption,
                            color = colors.inkFaint
                        )
                    }
                }
            }

            is ChatToolDetail.Change -> {
                val entries = detail.files.ifEmpty {
                    listOf(ChatFileChange(detail.path, detail.added, detail.removed, detail.lines))
                }
                entries.forEach { file ->
                    Row(
                        Modifier.semantics(mergeDescendants = true) { contentDescription = file.path },
                        horizontalArrangement = Arrangement.spacedBy(6.dp)
                    ) {
                        Text(
                            lastName(file.path),
                            style = ChatType.monoCaption,
                            color = colors.inkMuted,
                            maxLines = 1,
                            overflow = TextOverflow.MiddleEllipsis,
                            modifier = Modifier.weight(1f, fill = false)
                        )
                        Text("+${file.added}", style = ChatType.monoCaption, color = colors.ready)
                        Text("−${file.removed}", style = ChatType.monoCaption, color = colors.danger)
                    }
                    ChangeLines(file.lines)
                }
            }

            is ChatToolDetail.Output -> Printed("", detail.text)

            is ChatToolDetail.Mcp -> {
                val name = listOf(detail.server, detail.tool).filter(String::isNotBlank).joinToString(" / ")
                val ms = detail.ms?.let {
                    if (it >=
                        1_000L
                    ) {
                        ChatWords.duration(it)
                    } else {
                        stringResource(R.string.chat_milliseconds, it)
                    }
                }
                Text(listOfNotNull(name, ms).joinToString("  "), style = ChatType.monoCaption, color = colors.ink)
                for ((label, value, danger) in listOf(
                    Triple(R.string.chat_input, detail.input, false),
                    Triple(R.string.chat_output, detail.output, false),
                    Triple(R.string.chat_error, detail.error, true)
                )) {
                    if (value.isNotEmpty()) {
                        Text(
                            stringResource(label),
                            style = KodosiType.caption,
                            color = if (danger) colors.danger else colors.inkMuted
                        )
                        if (danger) {
                            SelectionContainer {
                                Text(value, style = KodosiType.footnote, color = colors.danger)
                            }
                        } else {
                            Printed(value, "")
                        }
                    }
                }
            }

            is ChatToolDetail.Question -> SelectionContainer {
                Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    detail.questions.forEachIndexed { index, question ->
                        Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                            Text(question.question, style = KodosiType.footnote, color = colors.inkMuted)
                            detail.answers.getOrNull(index)?.let {
                                Text(
                                    it,
                                    style = KodosiType.footnote.copy(fontWeight = FontWeight.SemiBold),
                                    color = colors.ink
                                )
                            }
                        }
                    }
                }
            }

            is ChatToolDetail.Plan -> SelectionContainer {
                ChatProse(detail.text, live = writing != null, writing = writing)
            }

            is ChatToolDetail.Agent -> {
                if (detail.steps > 0 || detail.children.isEmpty()) {
                    Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        if (detail.name.isNotEmpty()) {
                            Text(detail.name, style = ChatType.monoCaption, color = colors.ink)
                        }
                        Text(
                            pluralStringResource(R.plurals.chat_steps, detail.steps, detail.steps),
                            style = ChatType.monoCaption,
                            color = colors.inkFaint
                        )
                    }
                }
                detail.doing?.let { step ->
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        AppIcon(ChatWords.symbol(step.kind), Modifier.size(11.dp), tint = colors.inkFaint)
                        Spacer(Modifier.width(6.dp))
                        Text(
                            step.target,
                            style = ChatType.monoCaption,
                            color = colors.inkMuted,
                            maxLines = 1,
                            overflow = TextOverflow.MiddleEllipsis
                        )
                    }
                }
                if (detail.said.isNotEmpty()) {
                    Text(
                        rememberLines(detail.said),
                        style = KodosiType.footnote,
                        color = colors.inkMuted,
                        maxLines = 6,
                        overflow = TextOverflow.Ellipsis
                    )
                }
                for (child in detail.children) {
                    val state = when (child.state) {
                        ChatToolState.PREPARING -> R.string.chat_preparing
                        ChatToolState.ASKING -> R.string.sign_question
                        ChatToolState.RUNNING -> R.string.running
                        ChatToolState.DONE -> R.string.sign_done
                        ChatToolState.FAILED -> R.string.sign_failed
                        ChatToolState.DENIED -> R.string.chat_denied
                        ChatToolState.STOPPED -> R.string.chat_stopped_step
                    }
                    Column {
                        Text(
                            listOf(child.name.ifBlank { child.id }, child.model, stringResource(state))
                                .filter(String::isNotBlank).joinToString("  "),
                            style = KodosiType.footnote,
                            color = colors.ink
                        )
                        if (child.text.isNotBlank()) {
                            SelectionContainer {
                                Text(child.text, style = KodosiType.caption, color = colors.inkMuted)
                            }
                        }
                    }
                }
            }

            null -> Unit
        }
        if (tool.detailPictures.isNotEmpty()) StepPictures(tool.detailPictures)
    }
}

@Composable
private fun Printed(text: String, output: String) {
    val colors = KodosiTheme.colors
    val scroll = rememberScrollState()
    CodeWell(Modifier.fillMaxWidth()) {
        Box(Modifier.heightIn(max = 180.dp).verticalScroll(scroll, reverseScrolling = output.isNotEmpty())) {
            SelectionContainer {
                Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    if (text.isNotEmpty()) Text(text, style = ChatType.mono, color = colors.ink)
                    if (output.isNotEmpty()) Text(output, style = ChatType.mono, color = colors.inkMuted)
                }
            }
        }
    }
}

@Composable
internal fun ChangeLines(lines: List<ChangeLine>, modifier: Modifier = Modifier) {
    val colors = KodosiTheme.colors
    CodeWell(modifier.fillMaxWidth()) {
        SelectionContainer {
            Column {
                lines.take(SHOWN_CHANGE_LINES).forEach { line ->
                    val color = when (line.sign) {
                        ChangeSign.ADDED -> colors.ready
                        ChangeSign.REMOVED -> colors.danger
                        ChangeSign.SAME -> colors.inkFaint
                    }
                    val fill = when (line.sign) {
                        ChangeSign.ADDED -> colors.readySoft
                        ChangeSign.REMOVED -> colors.dangerSoft
                        ChangeSign.SAME -> colors.well
                    }
                    Row(Modifier.fillMaxWidth().background(fill).padding(horizontal = 4.dp)) {
                        Text(
                            when (line.sign) {
                                ChangeSign.ADDED -> "+"
                                ChangeSign.REMOVED -> "−"
                                ChangeSign.SAME -> " "
                            },
                            style = ChatType.mono,
                            color = color
                        )
                        Spacer(Modifier.width(6.dp))
                        Text(
                            line.text,
                            style = ChatType.mono,
                            color = colors.ink,
                            maxLines = 4,
                            overflow = TextOverflow.Ellipsis
                        )
                    }
                }
                if (lines.size > SHOWN_CHANGE_LINES) Text("…", style = ChatType.mono, color = colors.inkFaint)
            }
        }
    }
}
