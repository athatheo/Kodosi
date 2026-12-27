package com.kodosi.mobile.dosi

import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsFocusedAsState
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.canvas.CanvasArrival
import com.kodosi.mobile.canvas.CanvasKey
import com.kodosi.mobile.canvas.screen.WindowControls
import com.kodosi.mobile.chat.dock.rememberDockAttachments
import com.kodosi.mobile.chat.draft.DraftActions
import com.kodosi.mobile.chat.draft.LocalDraftActions
import com.kodosi.mobile.chat.thread.ChatFind
import com.kodosi.mobile.chat.thread.rememberThreadFind
import com.kodosi.mobile.sessions.RuntimeSession
import com.kodosi.mobile.talk.TalkNoteLine
import com.kodosi.mobile.ui.ActionIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.ConfirmDialog
import com.kodosi.mobile.ui.EmptyState
import com.kodosi.mobile.ui.ErrorNote
import com.kodosi.mobile.ui.Fading
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.LatestKey
import com.kodosi.mobile.ui.MenuKey
import com.kodosi.mobile.ui.OfflineNote
import com.kodosi.mobile.ui.PageHeader
import com.kodosi.mobile.ui.ProgressCaption
import com.kodosi.mobile.ui.Unfolding
import com.kodosi.mobile.ui.compactIme
import com.kodosi.mobile.ui.rememberEndFollowing
import com.kodosi.mobile.ui.rememberHideKeyboard
import com.kodosi.mobile.ui.snappy

@Composable
fun DosiScreen(
    model: AppModel,
    back: (() -> Unit)?,
    canvas: (RuntimeSession, String?) -> Unit,
    target: (DosiTarget) -> Unit
) {
    val state by model.dosi.state.collectAsStateWithLifecycle()
    val account by model.account.state.collectAsStateWithLifecycle()
    val computers = state.computers(account)
    val talk = model.dosiTalk
    val computer = talk.computer ?: state.status.computer
    val shown = state.canvas(account, talk.computer)
    val draft = model.dosi.draft
    val attachments = rememberDockAttachments(draft.attachments, draft.scope)
    val field = remember { FocusRequester() }
    val typing = remember { MutableInteractionSource() }
    val composing by typing.collectIsFocusedAsState()
    LaunchedEffect(state.asked) {
        val asked = state.asked ?: return@LaunchedEffect
        draft.unsent.line(asked)
        model.dosi.asked()
        field.requestFocus()
    }
    val talking = talk.phase != DosiTalk.Phase.OFF
    val startTalk = rememberDosiTalk(model, state.talkComputer(account) != null, computer)
    val hideKeyboard = rememberHideKeyboard()
    val scroll = rememberLazyListState()
    val rows = remember(state.items, state.lines) { state.rows() }
    val end = rows.size + 1 + listOf(state.status.pending, state.status.workingOn != null).count { it }
    val following = rememberEndFollowing(scroll, end)
    var finding by rememberSaveable { mutableStateOf(false) }
    val before = if (state.earlier) 1 else 0
    val find = rememberThreadFind(rows, finding, scroll, following, model.dosi::writing, before) { index, row, needle ->
        row.findCandidates(index, needle, model.dosi)
    }
    val open = !talking && !draft.sending && computer != null && state.status.takesMessages
    val drafts = remember(draft) {
        DraftActions(draft.words) { words ->
            draft.words.edit {
                append(words)
                selection = TextRange(length)
            }
            field.requestFocus()
        }
    }.takeIf { open }
    val short = compactIme()
    Column(Modifier.fillMaxSize().imePadding()) {
        // In landscape the rail still offers a way out while the keyboard takes most of the height.
        if (!short || back != null) {
            DosiHeader(model, back, shown, canvas, written = rows.isNotEmpty()) { finding = true }
        }
        ChatFind(find) {
            finding = false
            hideKeyboard()
        }
        Box(Modifier.weight(1f)) {
            shown?.let { session -> CanvasArrival(model.canvas, session) { canvas(session, it) } }
            CompositionLocalProvider(LocalDraftActions provides drafts) {
                DosiThread(model, state, rows, find, scroll, following, canvas, target) {
                    if (computers.isEmpty()) {
                        EmptyState(
                            stringResource(R.string.no_computer),
                            stringResource(R.string.dosi_enable_computer),
                            AppSymbol.DOSI
                        )
                    } else if (computer == null) {
                        Text(stringResource(R.string.choose_computer), style = KodosiType.body)
                    } else {
                        DosiWelcome(state.mood(listening = composing), model.dosi.canSubmit(account)) { ask ->
                            model.act { model.dosi.send(ask, computer) }
                        }
                    }
                }
            }
        }
        if (!finding && !short) {
            LatestKey({ following.behind }, Modifier.align(Alignment.CenterHorizontally)) {
                following.on = true
                scroll.animateScrollToItem(end)
            }
        }
        if (shown != null) WindowControls(model, shown, microphoneBusy = talking)
        val reachable = computer != null && account.isOnline(computer.device) &&
            (attachments.attached.isEmpty() || shown?.isConnected == true)
        Unfolding(computers.isNotEmpty() && (computers.size > 1 || !reachable)) {
            DosiComputers(
                computers,
                computer,
                reachable,
                enabled = !talking && !draft.sending,
                model.dosi::pick,
                Modifier.padding(horizontal = 12.dp)
            )
        }
        DosiConnection(model, account.online, state, Modifier.fillMaxWidth().padding(horizontal = 12.dp))
        Unfolding(attachments.refusal ?: draft.failure) { ErrorNote(it, Modifier.padding(horizontal = 12.dp)) }
        TalkNoteLine(talk.note, startTalk) { talk.note = null }
        TalkNotificationNote(model, talking)
        if (composing && open && !finding && state.status.questions == 0) DosiMentions(model, draft.words)
        Fading(talking, sizing = snappy<IntSize>()) { inTalk ->
            if (inTalk) {
                DosiTalkBar(
                    talk.shown.takeIf { talk.phase == DosiTalk.Phase.ON },
                    { talk.level },
                    state.mood(),
                    talk.usingSoniox,
                    talk::end
                )
            } else {
                DosiComposer(model, state, account, attachments, field, typing) {
                    hideKeyboard()
                    startTalk()
                }
            }
        }
    }
}

@Composable
private fun DosiHeader(
    model: AppModel,
    back: (() -> Unit)?,
    shown: RuntimeSession?,
    canvas: (RuntimeSession, String?) -> Unit,
    written: Boolean,
    find: () -> Unit
) {
    var renewing by remember { mutableStateOf(false) }
    var settings by rememberSaveable { mutableStateOf(false) }
    val hideKeyboard = rememberHideKeyboard()
    val leave = back?.let { exit ->
        {
            hideKeyboard()
            exit()
        }
    }
    PageHeader(stringResource(R.string.dosi), leave, actions = {
        if (shown?.canvas?.isEmpty == false) {
            CanvasKey(model.canvas, shown.id) { canvas(shown, null) }
        }
        ActionIcon(AppSymbol.SETTINGS, R.string.dosi_settings, {
            hideKeyboard()
            settings = true
        })
        if (written) {
            MenuKey(AppSymbol.MORE, R.string.more) {
                Item(stringResource(R.string.chat_find)) { find() }
                Item(stringResource(R.string.new_chat)) { renewing = true }
            }
        }
    })
    if (settings) DosiSettings(model) { settings = false }
    if (renewing) {
        ConfirmDialog(
            stringResource(R.string.new_chat_title),
            stringResource(R.string.new_chat_message),
            stringResource(R.string.start_new_chat),
            { renewing = false },
            destructive = true
        ) { model.act { model.dosi.renew() } }
    }
}

/** Why Dosi does not answer now. */
@Composable
private fun DosiConnection(model: AppModel, online: Boolean, state: DosiState, modifier: Modifier) {
    val problem = state.snapshot?.syncProblem
    when {
        !online -> OfflineNote(model.account::retryConnection, modifier)

        problem != null -> Text(
            problem,
            modifier = modifier.semantics { liveRegion = LiveRegionMode.Polite },
            style = KodosiType.footnote,
            color = KodosiTheme.colors.inkMuted
        )

        state.status.state == DosiStatus.State.CONNECTING -> ProgressCaption(state.status.line, modifier)
    }
}
