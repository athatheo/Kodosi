package com.kodosi.mobile.dosi

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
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
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.R
import com.kodosi.mobile.chat.ChatType
import com.kodosi.mobile.chat.ChatWords
import com.kodosi.mobile.projects.Project
import com.kodosi.mobile.runtime.number
import com.kodosi.mobile.runtime.string
import com.kodosi.mobile.runtime.strings
import com.kodosi.mobile.sessions.RuntimeSession
import com.kodosi.mobile.sessions.StatusForm
import com.kodosi.mobile.ui.AgentMark
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.Elevation
import com.kodosi.mobile.ui.KodosiSpinner
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.ProjectMark
import com.kodosi.mobile.ui.Radius
import com.kodosi.mobile.ui.SelectableWords
import com.kodosi.mobile.ui.StatusSign
import com.kodosi.mobile.ui.Unfolding
import com.kodosi.mobile.ui.fade
import com.kodosi.mobile.ui.raised
import com.kodosi.mobile.ui.snappy
import kotlinx.serialization.json.JsonObject

private data class DosiTargetRef(val kind: String, val value: String)

private fun DosiItem.targetRef(): DosiTargetRef? {
    val t = body["target"] as? JsonObject ?: return null
    val kind = t.string("kind") ?: return null
    val value = t.string("value").orEmpty()
    return DosiTargetRef(kind, value)
}

@Composable
private fun DosiItem.toolReceipt(): String {
    val action = body.string("action").orEmpty()
    val running = body.string("status").orEmpty() == "running"
    val ref = targetRef()
    val place = when (ref?.kind) {
        "terminals" -> stringResource(R.string.dosi_target_sessions)
        "projects" -> stringResource(R.string.dosi_target_projects)
        "file" -> if (action == "show") ref.value.substringAfterLast('/').substringAfterLast('\\') else ref.value
        else -> ref?.value
    }?.takeIf(String::isNotBlank)
    val said = body.string("text")?.trim()?.lineSequence()?.firstOrNull()?.takeIf(String::isNotBlank)
    if (said != null) {
        val (alone, about) = dosiSaidRes(action, running)
        val phrase = stringResource(about, said).ifBlank { stringResource(alone) }
        return if (place != null) "$phrase, $place" else phrase
    }
    val (alone, about) = dosiDeedRes(action, running)
    return if (place != null) stringResource(about, place) else stringResource(alone)
}

private fun dosiDeedRes(action: String, running: Boolean): Pair<Int, Int> = when (action) {
    "look" -> if (running) {
        R.string.dosi_act_look_doing to R.string.dosi_act_look_doing_about
    } else {
        R.string.dosi_act_look_done to R.string.dosi_act_look_done_about
    }

    "read" -> if (running) {
        R.string.dosi_act_read_doing to R.string.dosi_act_read_doing_about
    } else {
        R.string.dosi_act_read_done to R.string.dosi_act_read_done_about
    }

    "type" -> if (running) {
        R.string.dosi_act_type_doing to R.string.dosi_act_type_doing_about
    } else {
        R.string.dosi_act_type_done to R.string.dosi_act_type_done_about
    }

    "press" -> if (running) {
        R.string.dosi_act_press_doing to R.string.dosi_act_press_doing_about
    } else {
        R.string.dosi_act_press_done to R.string.dosi_act_press_done_about
    }

    "start" -> if (running) {
        R.string.dosi_act_start_doing to R.string.dosi_act_start_doing_about
    } else {
        R.string.dosi_act_start_done to R.string.dosi_act_start_done_about
    }

    "interrupt" -> if (running) {
        R.string.dosi_act_interrupt_doing to R.string.dosi_act_interrupt_doing_about
    } else {
        R.string.dosi_act_interrupt_done to R.string.dosi_act_interrupt_done_about
    }

    "close" -> if (running) {
        R.string.dosi_act_close_doing to R.string.dosi_act_close_doing_about
    } else {
        R.string.dosi_act_close_done to R.string.dosi_act_close_done_about
    }

    "show" -> if (running) {
        R.string.dosi_act_show_doing to R.string.dosi_act_show_doing_about
    } else {
        R.string.dosi_act_show_done to R.string.dosi_act_show_done_about
    }

    "wait" -> if (running) {
        R.string.dosi_act_wait_doing to R.string.dosi_act_wait_doing_about
    } else {
        R.string.dosi_act_wait_done to R.string.dosi_act_wait_done_about
    }

    "post" -> if (running) {
        R.string.dosi_act_post_doing to R.string.dosi_act_post_doing_about
    } else {
        R.string.dosi_act_post_done to R.string.dosi_act_post_done_about
    }

    "run" -> if (running) {
        R.string.dosi_act_run_doing to R.string.dosi_act_run_doing_about
    } else {
        R.string.dosi_act_run_done to R.string.dosi_act_run_done_about
    }

    "write" -> if (running) {
        R.string.dosi_act_write_doing to R.string.dosi_act_write_doing_about
    } else {
        R.string.dosi_act_write_done to R.string.dosi_act_write_done_about
    }

    "edit" -> if (running) {
        R.string.dosi_act_edit_doing to R.string.dosi_act_edit_doing_about
    } else {
        R.string.dosi_act_edit_done to R.string.dosi_act_edit_done_about
    }

    "search" -> if (running) {
        R.string.dosi_act_search_doing to R.string.dosi_act_search_doing_about
    } else {
        R.string.dosi_act_search_done to R.string.dosi_act_search_done_about
    }

    "fetch" -> if (running) {
        R.string.dosi_act_fetch_doing to R.string.dosi_act_fetch_doing_about
    } else {
        R.string.dosi_act_fetch_done to R.string.dosi_act_fetch_done_about
    }

    "plan" -> if (running) {
        R.string.dosi_act_plan_doing to R.string.dosi_act_plan_doing_about
    } else {
        R.string.dosi_act_plan_done to R.string.dosi_act_plan_done_about
    }

    "delegate" -> if (running) {
        R.string.dosi_act_delegate_doing to R.string.dosi_act_delegate_doing_about
    } else {
        R.string.dosi_act_delegate_done to R.string.dosi_act_delegate_done_about
    }

    "remember" -> if (running) {
        R.string.dosi_act_remember_doing to R.string.dosi_act_remember_doing_about
    } else {
        R.string.dosi_act_remember_done to R.string.dosi_act_remember_done_about
    }

    "forget" -> if (running) {
        R.string.dosi_act_forget_doing to R.string.dosi_act_forget_doing_about
    } else {
        R.string.dosi_act_forget_done to R.string.dosi_act_forget_done_about
    }

    else -> if (running) {
        R.string.dosi_act_other_doing to R.string.dosi_act_other_doing_about
    } else {
        R.string.dosi_act_other_done to R.string.dosi_act_other_done_about
    }
}

private fun dosiSaidRes(action: String, running: Boolean): Pair<Int, Int> = when (action) {
    "type" -> if (running) {
        R.string.dosi_act_type_saying to R.string.dosi_act_type_saying_about
    } else {
        R.string.dosi_act_type_said to R.string.dosi_act_type_said_about
    }

    "press" -> if (running) {
        R.string.dosi_act_press_saying to R.string.dosi_act_press_saying_about
    } else {
        R.string.dosi_act_press_said to R.string.dosi_act_press_said_about
    }

    "post" -> if (running) {
        R.string.dosi_act_post_saying to R.string.dosi_act_post_saying_about
    } else {
        R.string.dosi_act_post_said to R.string.dosi_act_post_said_about
    }

    else -> dosiDeedRes(action, running)
}

private fun DosiItem.toolSymbol(): AppSymbol = when (targetRef()?.kind) {
    "url" -> AppSymbol.WEB

    "file" -> AppSymbol.FILE

    "query" -> AppSymbol.SEARCH

    "command" -> AppSymbol.PROMPT

    "terminal", "terminals" -> AppSymbol.TERMINAL

    "project", "projects" -> AppSymbol.PROJECTS

    "agent" -> AppSymbol.AGENTS

    else -> when (body.string("action")) {
        "read" -> AppSymbol.FILE
        "type" -> AppSymbol.KEYBOARD
        "start" -> AppSymbol.TERMINAL
        "interrupt" -> AppSymbol.STOP
        "close" -> AppSymbol.CLOSE
        "show" -> AppSymbol.CANVAS
        "wait" -> AppSymbol.CLOCK
        "post" -> AppSymbol.CHATS
        "run" -> AppSymbol.PROMPT
        "write" -> AppSymbol.COMPOSE
        "edit" -> AppSymbol.PENCIL
        "search" -> AppSymbol.SEARCH
        "fetch" -> AppSymbol.WEB
        "plan" -> AppSymbol.TASKS
        "delegate" -> AppSymbol.AGENTS
        "remember", "forget" -> AppSymbol.SPARKLE
        else -> AppSymbol.TOOLS
    }
}

private fun List<RuntimeSession>.matchSession(ref: String): RuntimeSession? =
    firstOrNull { it.id == ref || it.name == ref }
        ?: firstOrNull {
            (ref.length >= 4 && it.id.endsWith(ref)) || it.name.equals(ref, ignoreCase = true)
        }

private fun List<Project>.matchProject(ref: String): Project? = firstOrNull { it.id == ref || it.name == ref }
    ?: firstOrNull {
        (ref.length >= 4 && it.id.endsWith(ref)) || it.name.equals(ref, ignoreCase = true)
    }

@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun DosiWork(
    rowKey: String,
    items: List<DosiItem>,
    sessions: List<RuntimeSession>,
    projects: List<Project>,
    findTarget: String?,
    hold: () -> Unit,
    open: (DosiItem) -> Unit,
    openTarget: (String, String) -> Unit
) {
    val colors = KodosiTheme.colors
    var openStage by rememberSaveable(rowKey) { mutableStateOf(false) }
    var railOpen by rememberSaveable(rowKey) { mutableStateOf(false) }
    var thoughtOpen by rememberSaveable(rowKey) { mutableStateOf(false) }
    var memoryOpen by rememberSaveable(rowKey) { mutableStateOf(false) }
    var decisionsOpen by rememberSaveable(rowKey) { mutableStateOf(false) }
    var filesOpen by rememberSaveable(rowKey) { mutableStateOf(false) }
    var attention by remember(rowKey) { mutableStateOf<String?>(null) }

    val tools = remember(items) { items.filter { it.body.string("kind") == "tool" } }
    val reasoning = remember(items) {
        items.mapNotNull {
            if (it.body.string("kind") == "reasoning") {
                it.body.string("text")?.takeIf(String::isNotBlank)
            } else {
                null
            }
        }
    }
    val decisions = remember(items) {
        items.filter {
            it.body.string("kind") == "question" && it.body["answer"]?.toString()?.takeIf { a -> a != "null" } != null
        }
    }
    val memories = remember(tools) { tools.filter { it.body.string("action") in setOf("remember", "forget") } }
    val fileEdits = remember(tools) {
        tools.filter { it.body.string("action") in setOf("edit", "write") && it.targetRef()?.kind == "file" }
    }
    val railItems = remember(items) {
        items.filter { it.body.string("kind") in setOf("tool", "text", "question") }
    }
    val touched = remember(tools) {
        val seen = LinkedHashSet<DosiTargetRef>()
        tools.forEach { item ->
            val ref = item.targetRef()
            if (ref != null && ref.kind in setOf("terminal", "project") && ref.value.isNotBlank()) {
                seen += ref
            }
        }
        seen.toList()
    }
    val running = remember(tools) { tools.any { it.body.string("status") == "running" } }
    val failedCount = remember(tools) { tools.count { it.body.string("status") == "failed" } }
    val seconds = remember(items) {
        val reported = items.sumOf {
            if (it.body.string("kind") == "reasoning") (it.body.number("seconds") ?: 0L) else 0L
        }
        if (reported > 0L) {
            reported
        } else {
            val first = items.firstOrNull()?.at ?: 0L
            val last = items.lastOrNull()?.at ?: 0L
            if (first > 0L && last > first) ((last - first) / 1000L).takeIf { it >= 1L } ?: 0L else 0L
        }
    }

    LaunchedEffect(findTarget) {
        val target = findTarget ?: return@LaunchedEffect
        val matched = items.firstOrNull { it.id == target } ?: return@LaunchedEffect
        attention = null
        openStage = true
        when (matched.body.string("kind")) {
            "reasoning" -> thoughtOpen = true
            "question" -> decisionsOpen = true
            else -> railOpen = true
        }
    }

    val chevronTurn by animateFloatAsState(if (openStage) 90f else 0f, snappy(), label = "dosi trail chevron")
    val expandedDesc = stringResource(if (openStage) R.string.chat_hide_steps else R.string.chat_show_steps)

    Column(Modifier.fillMaxWidth()) {
        // Stage 0: Quiet 1-line-above header with stacked touched session/project sigils
        Row(
            Modifier.fillMaxWidth()
                .heightIn(min = 44.dp)
                .semantics { stateDescription = expandedDesc }
                .clickable(
                    remember { MutableInteractionSource() },
                    indication = null,
                    role = Role.Button
                ) {
                    hold()
                    openStage = !openStage
                },
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(6.dp)
        ) {
            AppIcon(
                AppSymbol.DISCLOSURE,
                Modifier.size(9.dp).graphicsLayer { rotationZ = chevronTurn },
                tint = colors.inkFaint
            )
            if (touched.isNotEmpty()) {
                Row(horizontalArrangement = Arrangement.spacedBy((-4).dp)) {
                    touched.take(4).forEach { ref ->
                        DosiMiniMark(ref, sessions, projects, size = 15)
                    }
                }
            }
            if (running) {
                KodosiSpinner(Modifier.size(12.dp))
                val activeStep = tools.lastOrNull { it.body.string("status") == "running" }
                Text(
                    activeStep?.toolReceipt() ?: stringResource(R.string.running),
                    style = KodosiType.footnote,
                    color = colors.ink,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f, fill = false)
                )
            } else {
                val summary = when {
                    tools.isEmpty() && decisions.isEmpty() && reasoning.isNotEmpty() ->
                        stringResource(R.string.chat_thought)

                    tools.isEmpty() && decisions.isNotEmpty() ->
                        pluralStringResource(R.plurals.chat_decisions, decisions.size, decisions.size)

                    decisions.isNotEmpty() ->
                        pluralStringResource(R.plurals.chat_steps, tools.size, tools.size) + ", " +
                            pluralStringResource(R.plurals.chat_decisions, decisions.size, decisions.size)

                    else -> pluralStringResource(R.plurals.chat_steps, tools.size, tools.size)
                }
                Text(
                    summary,
                    style = KodosiType.footnote,
                    color = colors.inkMuted,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis
                )
            }
            if (failedCount > 0) {
                Box(Modifier.size(6.dp).clip(CircleShape).background(colors.caution))
                Text(
                    pluralStringResource(R.plurals.chat_count_failed, failedCount, failedCount),
                    style = KodosiType.footnote,
                    color = colors.caution,
                    maxLines = 1
                )
            }
            if (!running && seconds > 0L) {
                Text(
                    ChatWords.duration(seconds * 1000L),
                    style = KodosiType.footnote,
                    color = colors.inkFaint,
                    maxLines = 1
                )
            }
        }

        // Stage 1: Borderless solid top-left-lit raised chips
        val hasChips = failedCount > 0 || reasoning.isNotEmpty() || touched.isNotEmpty() || memories.isNotEmpty() ||
            decisions.isNotEmpty() || fileEdits.isNotEmpty()
        val showRail = !hasChips || railOpen
        AnimatedVisibility(
            openStage,
            enter = fadeIn(fade()) + expandVertically(snappy()),
            exit = fadeOut(fade()) + shrinkVertically(snappy())
        ) {
            Column(
                Modifier.fillMaxWidth().padding(top = 4.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp)
            ) {
                if (hasChips) {
                    FlowRow(
                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                        verticalArrangement = Arrangement.spacedBy(6.dp)
                    ) {
                        if (failedCount > 0) {
                            DosiChip(
                                label = pluralStringResource(R.plurals.chat_count_failed, failedCount, failedCount),
                                caution = true,
                                dot = true
                            ) {
                                hold()
                                attention = tools.firstOrNull { it.body.string("status") == "failed" }?.id
                                railOpen = true
                            }
                        }
                        if (reasoning.isNotEmpty()) {
                            DosiChip(
                                label = stringResource(R.string.chat_thought),
                                active = thoughtOpen
                            ) {
                                hold()
                                thoughtOpen = !thoughtOpen
                            }
                        }
                        touched.take(3).forEach { ref ->
                            val label = when (ref.kind) {
                                "terminal" -> sessions.matchSession(ref.value)?.name ?: ref.value
                                "project" -> projects.matchProject(ref.value)?.name ?: ref.value
                                else -> ref.value
                            }
                            DosiTargetChip(
                                ref = ref,
                                label = label,
                                sessions = sessions,
                                projects = projects
                            ) { openTarget(ref.kind, ref.value) }
                        }
                        if (memories.isNotEmpty()) {
                            DosiChip(
                                label = stringResource(R.string.dosi_memory),
                                active = memoryOpen,
                                leading = AppSymbol.SPARKLE
                            ) {
                                hold()
                                memoryOpen = !memoryOpen
                            }
                        }
                        if (decisions.isNotEmpty()) {
                            DosiChip(
                                label = pluralStringResource(R.plurals.chat_decisions, decisions.size, decisions.size),
                                active = decisionsOpen,
                                leading = AppSymbol.CHECK,
                                readyIcon = true
                            ) {
                                hold()
                                decisionsOpen = !decisionsOpen
                            }
                        }
                        if (fileEdits.isNotEmpty()) {
                            DosiChip(
                                label = pluralStringResource(
                                    R.plurals.chat_changed_files,
                                    fileEdits.size,
                                    fileEdits.size
                                )
                                    .replaceFirstChar { it.titlecase() },
                                active = filesOpen
                            ) {
                                hold()
                                filesOpen = !filesOpen
                            }
                        }
                        if (railItems.isNotEmpty()) {
                            val railChevron by animateFloatAsState(
                                if (railOpen) 90f else 0f,
                                snappy(),
                                label = "dosi rail"
                            )
                            Row(
                                Modifier.heightIn(min = 36.dp)
                                    .clickable(
                                        remember { MutableInteractionSource() },
                                        indication = null,
                                        role = Role.Button
                                    ) {
                                        hold()
                                        railOpen = !railOpen
                                    }
                                    .padding(horizontal = 8.dp),
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.spacedBy(4.dp)
                            ) {
                                val count = if (tools.isEmpty()) railItems.size else tools.size
                                Text(
                                    if (railOpen) {
                                        stringResource(R.string.chat_hide_steps_short)
                                    } else {
                                        pluralStringResource(R.plurals.chat_all_steps, count, count)
                                    },
                                    style = KodosiType.caption,
                                    color = colors.inkFaint
                                )
                                AppIcon(
                                    AppSymbol.DISCLOSURE,
                                    Modifier.size(8.dp).graphicsLayer { rotationZ = railChevron },
                                    tint = colors.inkFaint
                                )
                            }
                        }
                    }
                }

                // Thought well (160.dp cap)
                if (thoughtOpen && reasoning.isNotEmpty()) {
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

                // Memory well
                if (memoryOpen && memories.isNotEmpty()) {
                    Column(
                        Modifier.fillMaxWidth()
                            .clip(RoundedCornerShape(8.dp))
                            .background(colors.well)
                            .padding(10.dp),
                        verticalArrangement = Arrangement.spacedBy(6.dp)
                    ) {
                        memories.forEach { item ->
                            Row(
                                verticalAlignment = Alignment.Top,
                                horizontalArrangement = Arrangement.spacedBy(6.dp)
                            ) {
                                AppIcon(
                                    AppSymbol.SPARKLE,
                                    Modifier.padding(top = 2.dp).size(11.dp),
                                    tint = colors.inkFaint
                                )
                                SelectionContainer {
                                    Text(item.toolReceipt(), style = KodosiType.footnote, color = colors.inkMuted)
                                }
                            }
                        }
                    }
                }

                // Decisions well
                if (decisionsOpen && decisions.isNotEmpty()) {
                    Column(
                        Modifier.fillMaxWidth()
                            .clip(RoundedCornerShape(8.dp))
                            .background(colors.well)
                            .padding(10.dp),
                        verticalArrangement = Arrangement.spacedBy(6.dp)
                    ) {
                        val notAnswered = stringResource(R.string.dosi_not_answered)
                        decisions.forEach { item ->
                            val q = item.body.string("question").orEmpty()
                            val ans = item.body.strings("answer")
                            Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                                Text(q, style = KodosiType.caption, color = colors.inkFaint)
                                Row(
                                    verticalAlignment = Alignment.CenterVertically,
                                    horizontalArrangement = Arrangement.spacedBy(5.dp)
                                ) {
                                    AppIcon(
                                        if (ans.isNotEmpty()) AppSymbol.CHECK else AppSymbol.EMPTY,
                                        Modifier.size(10.dp),
                                        tint = if (ans.isNotEmpty()) colors.ready else colors.inkFaint
                                    )
                                    Text(
                                        if (ans.isNotEmpty()) ans.joinToString(", ") else notAnswered,
                                        style = KodosiType.footnote,
                                        color = colors.ink
                                    )
                                }
                            }
                        }
                    }
                }

                // Changed files list
                if (filesOpen && fileEdits.isNotEmpty()) {
                    Column(
                        Modifier.fillMaxWidth()
                            .clip(RoundedCornerShape(8.dp))
                            .background(colors.well)
                            .padding(10.dp),
                        verticalArrangement = Arrangement.spacedBy(4.dp)
                    ) {
                        fileEdits.forEach { item ->
                            Row(
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.spacedBy(6.dp)
                            ) {
                                AppIcon(
                                    if (item.body.string("action") == "write") AppSymbol.COMPOSE else AppSymbol.PENCIL,
                                    Modifier.size(11.dp),
                                    tint = colors.inkFaint
                                )
                                Text(
                                    item.targetRef()?.value ?: item.toolReceipt(),
                                    style = ChatType.monoCaption,
                                    color = colors.ink,
                                    maxLines = 1,
                                    overflow = TextOverflow.StartEllipsis
                                )
                            }
                        }
                    }
                }

                // Stage 2: Trimmed hairline vertical rail behind solid icon/sigil badges
                if (showRail && railItems.isNotEmpty()) {
                    val hairline = colors.hairline
                    Column(
                        Modifier.fillMaxWidth()
                            .drawBehind {
                                val top = 24.dp.toPx().coerceAtMost(size.height / 2f)
                                val bottom = (size.height - 24.dp.toPx()).coerceAtLeast(top)
                                if (bottom > top) {
                                    drawLine(
                                        hairline,
                                        Offset(11.dp.toPx(), top),
                                        Offset(11.dp.toPx(), bottom),
                                        1.dp.toPx()
                                    )
                                }
                            }
                            .padding(bottom = 4.dp)
                    ) {
                        railItems.forEach { item ->
                            key(item.id) {
                                DosiStepLine(
                                    item = item,
                                    sessions = sessions,
                                    projects = projects,
                                    showAttention = item.id == attention || item.id == findTarget,
                                    hold = hold,
                                    open = open
                                )
                            }
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun DosiMiniMark(ref: DosiTargetRef, sessions: List<RuntimeSession>, projects: List<Project>, size: Int) {
    val colors = KodosiTheme.colors
    val shape = RoundedCornerShape((size * 0.3f).dp)
    Box(
        Modifier.size(size.dp)
            .border(1.5.dp, colors.ground, shape)
            .clip(shape),
        contentAlignment = Alignment.Center
    ) {
        when (ref.kind) {
            "terminal" -> {
                val s = sessions.matchSession(ref.value)
                if (s != null) {
                    AgentMark(s.agent, size.dp, account = s.programAccount)
                } else {
                    Box(Modifier.size(size.dp).background(colors.lifted), contentAlignment = Alignment.Center) {
                        AppIcon(AppSymbol.TERMINAL, Modifier.size((size - 5).dp), tint = colors.inkMuted)
                    }
                }
            }

            "project" -> {
                val p = projects.matchProject(ref.value)
                ProjectMark(p?.id ?: ref.value, size.dp)
            }

            else -> {
                Box(Modifier.size(size.dp).background(colors.lifted), contentAlignment = Alignment.Center) {
                    AppIcon(AppSymbol.TOOLS, Modifier.size((size - 5).dp), tint = colors.inkMuted)
                }
            }
        }
    }
}

@Composable
private fun DosiChip(
    label: String,
    active: Boolean = false,
    caution: Boolean = false,
    dot: Boolean = false,
    leading: AppSymbol? = null,
    readyIcon: Boolean = false,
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
    }
}

@Composable
private fun DosiTargetChip(
    ref: DosiTargetRef,
    label: String,
    sessions: List<RuntimeSession>,
    projects: List<Project>,
    onClick: () -> Unit
) {
    val colors = KodosiTheme.colors
    val shape = RoundedCornerShape(50)
    Row(
        Modifier.heightIn(min = 36.dp)
            .raised(colors, shape, fill = colors.raised)
            .clip(shape)
            .clickable(role = Role.Button, onClick = onClick)
            .padding(horizontal = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp)
    ) {
        when (ref.kind) {
            "terminal" -> {
                val s = sessions.matchSession(ref.value)
                if (s != null) {
                    AgentMark(s.agent, 14.dp, account = s.programAccount)
                } else {
                    AppIcon(AppSymbol.TERMINAL, Modifier.size(12.dp), tint = colors.inkMuted)
                }
            }

            "project" -> {
                val p = projects.matchProject(ref.value)
                ProjectMark(p?.id ?: ref.value, 14.dp)
            }
        }
        Text(label, style = KodosiType.caption, color = colors.inkMuted, maxLines = 1, overflow = TextOverflow.Ellipsis)
        AppIcon(AppSymbol.OPEN, Modifier.size(10.dp), tint = colors.inkFaint)
    }
}

@Composable
private fun DosiStepLine(
    item: DosiItem,
    sessions: List<RuntimeSession>,
    projects: List<Project>,
    showAttention: Boolean,
    hold: () -> Unit,
    open: (DosiItem) -> Unit
) {
    val colors = KodosiTheme.colors
    val kind = item.body.string("kind")
    when (kind) {
        "tool" -> {
            val status = item.body.string("status").orEmpty()
            val failed = status == "failed"
            val running = status == "running"
            val output = item.body.string("output")?.takeIf(String::isNotBlank)
            val ref = item.targetRef()
            val canOpen =
                item.showsOnCanvas || ref?.kind in setOf("terminal", "project", "terminals", "projects", "url")
            var expanded by rememberSaveable(item.id) { mutableStateOf(showAttention && output != null) }
            LaunchedEffect(showAttention) { if (showAttention && output != null) expanded = true }
            val turn by animateFloatAsState(if (expanded) 90f else 0f, snappy(), label = "dosi step chevron")
            Column {
                Row(
                    Modifier.fillMaxWidth().heightIn(min = 48.dp)
                        .clickable(
                            enabled = output != null || canOpen,
                            interactionSource = remember { MutableInteractionSource() },
                            indication = null,
                            role = Role.Button
                        ) {
                            if (output != null) {
                                hold()
                                expanded = !expanded
                            } else if (canOpen) {
                                open(item)
                            }
                        },
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    DosiRailBadge(item, ref, failed, sessions, projects)
                    Spacer(Modifier.width(8.dp))
                    Text(
                        item.toolReceipt(),
                        style = ChatType.monoCaption,
                        color = if (running || failed) colors.ink else colors.inkMuted,
                        maxLines = 1,
                        overflow = TextOverflow.MiddleEllipsis,
                        modifier = Modifier.weight(1f)
                    )
                    if (running) {
                        Spacer(Modifier.width(6.dp))
                        KodosiSpinner(Modifier.size(12.dp))
                    } else if (failed) {
                        Spacer(Modifier.width(6.dp))
                        Box(Modifier.size(6.dp).clip(CircleShape).background(colors.caution))
                    }
                    if (canOpen) {
                        Box(
                            Modifier.size(32.dp).clickable(role = Role.Button) { open(item) },
                            contentAlignment = Alignment.Center
                        ) {
                            AppIcon(AppSymbol.OPEN, Modifier.size(12.dp), tint = colors.inkFaint)
                        }
                    }
                    if (output != null) {
                        Spacer(Modifier.width(4.dp))
                        AppIcon(
                            AppSymbol.DISCLOSURE,
                            Modifier.size(8.dp).graphicsLayer { rotationZ = turn },
                            tint = colors.inkFaint
                        )
                    }
                }
                Unfolding(expanded && output != null) {
                    Box(
                        Modifier.fillMaxWidth()
                            .padding(start = 30.dp, bottom = 6.dp)
                            .clip(RoundedCornerShape(8.dp))
                            .background(colors.well)
                            .padding(10.dp)
                    ) {
                        SelectableWords(output.orEmpty())
                    }
                }
            }
        }

        "text" -> {
            val words = item.body.string("text").orEmpty()
            if (words.isNotBlank()) {
                SelectionContainer {
                    Text(
                        words,
                        style = KodosiType.footnote,
                        color = colors.inkMuted,
                        modifier = Modifier.padding(start = 30.dp, top = 4.dp, bottom = 4.dp)
                    )
                }
            }
        }

        "question" -> {
            val q = item.body.string("question").orEmpty()
            val ans = item.body.strings("answer")
            val notAnswered = stringResource(R.string.dosi_not_answered)
            Row(Modifier.fillMaxWidth().heightIn(min = 48.dp), verticalAlignment = Alignment.CenterVertically) {
                DosiRailIconBadge(if (ans.isNotEmpty()) AppSymbol.CHECK else AppSymbol.EMPTY, failed = false)
                Text(
                    "$q → ${if (ans.isNotEmpty()) ans.joinToString(", ") else notAnswered}",
                    style = KodosiType.footnote,
                    color = colors.inkMuted,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis
                )
            }
        }
    }
}

@Composable
private fun DosiRailBadge(
    item: DosiItem,
    ref: DosiTargetRef?,
    failed: Boolean,
    sessions: List<RuntimeSession>,
    projects: List<Project>
) {
    val colors = KodosiTheme.colors
    if (failed) {
        DosiRailIconBadge(item.toolSymbol(), failed = true)
        return
    }
    val session = if (ref?.kind == "terminal") sessions.matchSession(ref.value) else null
    val project = if (ref?.kind == "project") projects.matchProject(ref.value) else null
    if (session != null || project != null) {
        Box(
            Modifier.size(22.dp)
                .background(colors.ground, RoundedCornerShape(7.dp))
                .padding(2.dp),
            contentAlignment = Alignment.Center
        ) {
            if (session != null) {
                AgentMark(session.agent, 18.dp, account = session.programAccount)
            } else if (project != null) {
                ProjectMark(project.id, 18.dp)
            }
        }
    } else {
        DosiRailIconBadge(item.toolSymbol(), failed = false)
    }
}

@Composable
private fun DosiRailIconBadge(symbol: AppSymbol, failed: Boolean) {
    val colors = KodosiTheme.colors
    val shape = RoundedCornerShape(6.dp)
    Box(
        Modifier.size(22.dp)
            .background(colors.ground, RoundedCornerShape(7.dp))
            .padding(1.dp)
            .raised(colors, shape, fill = colors.raised),
        contentAlignment = Alignment.Center
    ) {
        if (failed) {
            StatusSign(StatusForm.FAILED, 11.dp)
        } else {
            AppIcon(symbol, Modifier.size(11.dp), tint = colors.inkMuted)
        }
    }
}

@Composable
internal fun DosiNoticeView(tone: String, text: String?) {
    val colors = KodosiTheme.colors
    when (tone) {
        "stopped", "fresh" -> {
            val shape = RoundedCornerShape(50)
            Box(
                Modifier.raised(colors, shape, fill = colors.raised)
                    .padding(horizontal = 10.dp, vertical = 4.dp)
            ) {
                Text(
                    stringResource(if (tone == "fresh") R.string.dosi_fresh_start else R.string.chat_stopped),
                    style = ChatType.monoCaption,
                    color = colors.inkFaint
                )
            }
        }

        else -> {
            Column(
                Modifier.fillMaxWidth()
                    .raised(colors, RoundedCornerShape(Radius.lg), elevation = Elevation.RESTING)
                    .padding(horizontal = 12.dp, vertical = 11.dp),
                verticalArrangement = Arrangement.spacedBy(7.dp)
            ) {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp)
                ) {
                    AppIcon(
                        if (tone == "signIn") AppSymbol.KEY else AppSymbol.WARNING,
                        Modifier.size(14.dp),
                        tint = colors.caution,
                        solid = true
                    )
                    Text(
                        stringResource(if (tone == "signIn") R.string.dosi_sign_in else R.string.dosi_stopped),
                        style = KodosiType.subhead,
                        fontWeight = FontWeight.SemiBold,
                        color = colors.ink
                    )
                }
                if (!text.isNullOrBlank()) {
                    SelectableWords(text)
                }
            }
        }
    }
}
