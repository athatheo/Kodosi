package com.kodosi.mobile.chat.thread

import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.absoluteOffset
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.text.selection.SelectionState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Modifier
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.round
import com.kodosi.mobile.R
import com.kodosi.mobile.chat.CopyKey
import com.kodosi.mobile.chat.draft.LocalDraftActions
import com.kodosi.mobile.people.LocalReport
import com.kodosi.mobile.people.ReportTarget
import com.kodosi.mobile.talk.MessageReader
import com.kodosi.mobile.ui.ActionIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.KodosiMenu
import com.kodosi.mobile.ui.SpacedRow
import com.kodosi.mobile.ui.compactIme
import com.kodosi.mobile.ui.copyText
import com.kodosi.mobile.ui.spokenAction
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch

private val FootHeight = 48.dp

private val FootKeyInset = (-4).dp

@Composable
internal fun MessageKeys(text: String) {
    val reads = MessageReader.reading == text
    if (compactIme() && !reads) return
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    SpacedRow(2.dp, Modifier.height(FootHeight).offset(x = FootKeyInset)) {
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
internal fun MessageActions(
    text: String,
    hold: () -> Unit,
    modifier: Modifier = Modifier,
    live: Boolean = false,
    report: ReportTarget? = null,
    content: @Composable () -> Unit
) {
    val context = LocalContext.current
    val haptics = LocalHapticFeedback.current
    val scope = rememberCoroutineScope()
    val holding by rememberUpdatedState(hold)
    val drafts = LocalDraftActions.current
    val reads = MessageReader.reading == text
    val copies = !live && text.isNotEmpty()
    var menu by remember { mutableStateOf(false) }
    var pressed by remember { mutableStateOf(IntOffset.Zero) }
    var selecting by remember { mutableStateOf(false) }
    val selection = remember { SelectionState() }
    val showReport = LocalReport.current
    val actions = buildList {
        add(MessageAction(stringResource(R.string.copy)) { context.copyText(text) })
        add(MessageAction(stringResource(R.string.select_text)) { selecting = true })
        if (drafts != null) {
            add(MessageAction(stringResource(R.string.chat_quote)) { drafts.quote(text) })
            add(MessageAction(stringResource(R.string.chat_use_draft), drafts.empty) { drafts.reuse(text) })
        }
        add(
            MessageAction(stringResource(if (reads) R.string.stop_reading else R.string.read_aloud)) {
                if (reads) MessageReader.stop() else scope.launch { MessageReader.read(context, text) }
            }
        )
        if (report != null) add(MessageAction(stringResource(R.string.report_more)) { showReport(report) })
    }
    LaunchedEffect(selecting) {
        if (!selecting) return@LaunchedEffect
        withFrameNanos {}
        selection.selectAll()
        snapshotFlow { selection.selectedTexts.isEmpty() }.first { it }
        selecting = false
    }
    val hears = Modifier.pointerInput(text) {
        detectTapGestures(onLongPress = {
            haptics.performHapticFeedback(HapticFeedbackType.LongPress)
            holding()
            pressed = it.round()
            menu = true
        })
    }
    Box(
        modifier.semantics(mergeDescendants = true) {
            if (copies) customActions = actions.filter { it.enabled }.map { spokenAction(it.title, it.run) }
        }.then(if (copies && !selecting) hears else Modifier)
    ) {
        if (selecting) SelectionContainer(selection) { content() } else content()
        Box(Modifier.absoluteOffset { pressed }) {
            KodosiMenu(menu, { menu = false }) {
                actions.forEach { Item(it.title, enabled = it.enabled, choose = it.run) }
            }
        }
    }
}

private class MessageAction(val title: String, val enabled: Boolean = true, val run: () -> Unit)
