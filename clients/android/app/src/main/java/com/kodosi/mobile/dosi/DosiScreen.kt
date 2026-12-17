package com.kodosi.mobile.dosi

import android.Manifest
import androidx.activity.compose.LocalActivity
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.SizeTransform
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsFocusedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.material3.Text
import androidx.compose.material3.adaptive.currentWindowAdaptiveInfoV2
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.window.core.layout.WindowSizeClass
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.canvas.CanvasNotice
import com.kodosi.mobile.canvas.WindowControls
import com.kodosi.mobile.chat.CanvasResult
import com.kodosi.mobile.chat.ChatFile
import com.kodosi.mobile.chat.ChatFind
import com.kodosi.mobile.chat.ChatFindHit
import com.kodosi.mobile.chat.ChatMentionMatch
import com.kodosi.mobile.chat.ChatPeer
import com.kodosi.mobile.chat.ChatPeerList
import com.kodosi.mobile.chat.ChatProse
import com.kodosi.mobile.chat.ChatWords
import com.kodosi.mobile.chat.DraftActions
import com.kodosi.mobile.chat.FileTiles
import com.kodosi.mobile.chat.FindPassage
import com.kodosi.mobile.chat.LocalDraftActions
import com.kodosi.mobile.chat.LocalFindPassage
import com.kodosi.mobile.chat.MessageActions
import com.kodosi.mobile.chat.MessageKeys
import com.kodosi.mobile.chat.PersonWords
import com.kodosi.mobile.chat.Reasoning
import com.kodosi.mobile.chat.TalkNote
import com.kodosi.mobile.chat.TalkNoteLine
import com.kodosi.mobile.chat.matchMark
import com.kodosi.mobile.chat.rememberChatFind
import com.kodosi.mobile.chat.rememberDockAttachments
import com.kodosi.mobile.chat.rememberTalkStart
import com.kodosi.mobile.runtime.flag
import com.kodosi.mobile.runtime.number
import com.kodosi.mobile.runtime.objects
import com.kodosi.mobile.runtime.string
import com.kodosi.mobile.runtime.strings
import com.kodosi.mobile.sessions.RuntimeSession
import com.kodosi.mobile.ui.ActionIcon
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.ButtonKind
import com.kodosi.mobile.ui.ButtonSize
import com.kodosi.mobile.ui.ConfirmDialog
import com.kodosi.mobile.ui.DosiFace
import com.kodosi.mobile.ui.DosiMood
import com.kodosi.mobile.ui.Elevation
import com.kodosi.mobile.ui.EmptyState
import com.kodosi.mobile.ui.ErrorNote
import com.kodosi.mobile.ui.KodosiButton
import com.kodosi.mobile.ui.KodosiField
import com.kodosi.mobile.ui.KodosiMenu
import com.kodosi.mobile.ui.KodosiMenuItem
import com.kodosi.mobile.ui.KodosiTextButton
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.LatestKey
import com.kodosi.mobile.ui.LinkOpener
import com.kodosi.mobile.ui.LocalLinkOpener
import com.kodosi.mobile.ui.MessageComposer
import com.kodosi.mobile.ui.OfflineNote
import com.kodosi.mobile.ui.PageHeader
import com.kodosi.mobile.ui.ProgressCaption
import com.kodosi.mobile.ui.Radius
import com.kodosi.mobile.ui.Unfolding
import com.kodosi.mobile.ui.compactIme
import com.kodosi.mobile.ui.fade
import com.kodosi.mobile.ui.notificationSettingsIntent
import com.kodosi.mobile.ui.raised
import com.kodosi.mobile.ui.rememberEndFollowing
import com.kodosi.mobile.ui.rememberRuntimePermission
import com.kodosi.mobile.ui.snappy
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonObject

@Composable
fun DosiScreen(
    model: AppModel,
    back: (() -> Unit)?,
    canvas: (RuntimeSession, String?) -> Unit,
    target: (String, String) -> Unit
) {
    val state by model.dosi.state.collectAsStateWithLifecycle()
    val account by model.account.state.collectAsStateWithLifecycle()
    val computers = state.computers(account)
    val talk = model.dosiTalk
    val computer = talk.computer ?: state.computer(account)
    val shown = state.canvas(account, talk.computer)
    val news by model.canvas.news.collectAsStateWithLifecycle()
    var choosing by remember { mutableStateOf(false) }
    var renewing by remember { mutableStateOf(false) }
    val draft = model.dosi.draft
    val attachments = rememberDockAttachments(draft.attachments, draft.scope)
    val composer = remember { FocusRequester() }
    val typing = remember { MutableInteractionSource() }
    val composing by typing.collectIsFocusedAsState()
    LaunchedEffect(state.asked) {
        val asked = state.asked ?: return@LaunchedEffect
        draft.words.edit {
            if (length > 0) append("\n")
            append(asked)
        }
        model.dosi.asked()
        composer.requestFocus()
    }
    val scope = rememberCoroutineScope()
    val scroll = rememberLazyListState()
    var visible by remember { mutableStateOf(false) }
    var notificationsEnabled by remember { mutableStateOf(model.notifications.notificationsEnabled) }
    var dismissedNotificationNote by remember { mutableStateOf(false) }
    val notificationPermission = rememberRuntimePermission(
        Manifest.permission.POST_NOTIFICATIONS,
        model.preferences,
        ::notificationSettingsIntent
    ) { granted ->
        notificationsEnabled = model.notifications.notificationsEnabled
        if (granted) {
            DosiTalkService.refresh()
            model.updatePush(force = true)
        }
    }
    LifecycleResumeEffect(Unit) {
        visible = true
        notificationsEnabled = model.notifications.notificationsEnabled
        if (notificationPermission.granted && notificationsEnabled && DosiTalkService.talks) {
            DosiTalkService.refresh()
        }
        model.dosi.see()
        onPauseOrDispose { visible = false }
    }
    val talking = talk.phase != DosiTalk.Phase.OFF
    LaunchedEffect(talking) {
        if (!talking) dismissedNotificationNote = false
    }
    val canTalk = talk.available && state.talkComputer(account) != null
    val startTalk = key(draft, computer?.device) {
        rememberTalkStart({ talk.permitted }, { talk.note = TalkNote.MICROPHONE }) {
            if (model.dosi.draft === draft && computer != null) model.startDosiTalk(computer.device)
        }
    }
    val talkWanted by model.talkWanted.collectAsStateWithLifecycle()
    LaunchedEffect(talkWanted, canTalk, visible) {
        if (talkWanted && canTalk && visible) {
            model.cancelTalkWish()
            if (!talking) startTalk()
        }
    }
    val focus = LocalFocusManager.current
    val keyboard = LocalSoftwareKeyboardController.current
    val compact = !currentWindowAdaptiveInfoV2()
        .windowSizeClass
        .isWidthAtLeastBreakpoint(WindowSizeClass.WIDTH_DP_MEDIUM_LOWER_BOUND)
    val screen = LocalView.current
    val activity = LocalActivity.current
    DisposableEffect(talk) {
        onDispose {
            val leaves = activity?.isChangingConfigurations != true && model.isInFront && !model.lock.locked.value
            if (leaves) talk.end()
        }
    }
    DisposableEffect(talking) {
        screen.keepScreenOn = talking
        onDispose { screen.keepScreenOn = false }
    }
    val fading = fade<Float>()
    val sizing = snappy<IntSize>()
    val rows = remember(state.items, state.canvases, state.busy) { state.rows() }
    val lastReplyId = remember(state.items) {
        state.items.lastOrNull { it.body.string("kind") == "text" && !it.body.flag("live") }?.id
    }
    val deferredFooterIds = remember(rows) {
        rows.mapNotNull { if (it.kind == DosiRow.Kind.FOOTER) it.footerItemId else null }.toSet()
    }
    val queued = state.snapshot?.queued.orEmpty()
    val pending = state.snapshot?.state == "working" && state.questions.isEmpty() &&
        state.items.asReversed().takeWhile { it.turn == state.items.last().turn }
            .none { it.body.flag("live") || it.body.string("status") == "running" }
    val end = rows.size + queued.size + if (pending) 2 else 1
    val following = rememberEndFollowing(scroll, end)
    var finding by rememberSaveable { mutableStateOf(false) }
    val query = rememberTextFieldState()
    val needle = if (finding) query.text.trim().toString() else ""
    val matches = remember(needle, rows) {
        if (needle.isEmpty()) {
            emptyList()
        } else {
            rows.flatMapIndexed { index, row ->
                row.matchTargets(needle).map { ChatFindHit(index, it) }
            }
        }
    }
    val search = if (finding) rememberChatFind(needle, matches) else null
    val matchHit = search?.hit
    val matchRow = matchHit?.entryIndex
    val passage = remember(matchHit, needle) { matchHit?.let { FindPassage(needle) } }
    LaunchedEffect(matchHit, needle) {
        if (matchRow != null) {
            following.on = false
            scroll.scrollToItem(matchRow + if (state.earlier) 1 else 0)
        }
    }
    val drafts = remember(draft) {
        DraftActions(draft.words) { words ->
            draft.words.edit {
                append(words)
                selection = androidx.compose.ui.text.TextRange(length)
            }
            composer.requestFocus()
        }
    }.takeIf { !talking && !draft.sending && computer != null && state.connected }
    fun openConfirmed(item: DosiItem, displayed: DosiCanvasTarget?) {
        val latest = model.dosi.state.value
        val receipt = latest.items.singleOrNull { it.id == item.id } ?: return
        if (displayed == null || latest.canvasShowing(receipt) != displayed) return
        latest.canvases.singleOrNull { it.id == displayed.session }?.let { canvas(it, displayed.key) }
    }
    LaunchedEffect(state.items.lastOrNull()?.id, state.busy, visible) {
        if (visible) model.dosi.see()
    }
    var dosiMenu by remember { mutableStateOf(false) }
    Column(Modifier.fillMaxSize().imePadding()) {
        if (!compactIme()) {
            PageHeader(stringResource(R.string.dosi), back, actions = {
                if (shown != null && !shown.canvas?.partChanges().isNullOrEmpty()) {
                    ActionIcon(AppSymbol.CANVAS, R.string.canvas, { canvas(shown, null) })
                }
                ActionIcon(AppSymbol.COMPOSE, R.string.new_chat, { renewing = true }, enabled = state.connected)
                if (rows.isNotEmpty()) {
                    Box {
                        ActionIcon(AppSymbol.MENU, R.string.more, { dosiMenu = true }, open = dosiMenu)
                        KodosiMenu(dosiMenu, { dosiMenu = false }) {
                            KodosiMenuItem(text = { Text(stringResource(R.string.chat_find)) }, onClick = {
                                dosiMenu = false
                                finding = true
                            })
                        }
                    }
                }
            })
        }
        if (search != null) {
            ChatFind(query, search, close = {
                finding = false
                focus.clearFocus()
                keyboard?.hide()
            })
        }
        shown?.let { session ->
            news[session.id]?.let { key ->
                CanvasNotice(session, key, open = { canvas(session, key) }, dismiss = { model.canvas.saw(session) })
            }
        }
        Box(Modifier.weight(1f)) {
            LazyColumn(
                state = scroll,
                modifier = Modifier.fillMaxSize().nestedScroll(following),
                contentPadding = PaddingValues(start = 16.dp, top = 16.dp, end = 16.dp, bottom = 1.dp),
                verticalArrangement = Arrangement.spacedBy(14.dp)
            ) {
                if (state.earlier) {
                    item(key = "earlier") {
                        KodosiTextButton(onClick = { scope.launch { model.runAction { model.dosi.earlier() } } }) {
                            Text(stringResource(R.string.load_older))
                        }
                    }
                }
                if (state.snapshot != null && state.items.isEmpty()) {
                    item(key = "empty") {
                        Box(Modifier.fillParentMaxSize().animateItem(fade(), snappy(), fade()), Alignment.Center) {
                            if (computers.isEmpty()) {
                                EmptyState(
                                    stringResource(R.string.no_computer),
                                    stringResource(R.string.no_computer_message),
                                    AppSymbol.DOSI
                                )
                            } else if (computer == null) {
                                Text(stringResource(R.string.share_choose_computer), style = KodosiType.body)
                            } else {
                                DosiWelcome(state.mood(listening = composing), model.dosi.canSubmit(account)) { ask ->
                                    scope.launch(start = CoroutineStart.UNDISPATCHED) {
                                        model.runAction { model.dosi.send(ask, computer) }
                                    }
                                }
                            }
                        }
                    }
                }
                items(rows, key = { it.key }) { row ->
                    val isPerson =
                        row.kind == DosiRow.Kind.ITEM && row.items.firstOrNull()?.body?.string("kind") == "person"
                    val isMatchRow = matchHit != null && rows.getOrNull(matchHit.entryIndex)?.key == row.key
                    val rowTarget = if (isMatchRow) matchHit.targetId else null
                    LinksOf(row.items.firstOrNull()?.computer) {
                        Column(
                            Modifier.animateItem(
                                fade(),
                                snappy(),
                                fade()
                            ).matchMark(isMatchRow)
                        ) {
                            if (row.startsTurn && !isPerson) {
                                Row(
                                    Modifier.padding(bottom = 6.dp),
                                    verticalAlignment = Alignment.CenterVertically,
                                    horizontalArrangement = Arrangement.spacedBy(8.dp)
                                ) {
                                    val live = state.busy &&
                                        row.items.firstOrNull()?.turn == state.items.lastOrNull()?.turn
                                    DosiFace(if (live) state.mood() else DosiMood.RESTING, 22.dp, still = true)
                                    Text(
                                        stringResource(R.string.dosi),
                                        style = KodosiType.caption,
                                        color = KodosiTheme.colors.inkMuted
                                    )
                                    val at = row.items.firstOrNull()?.at ?: 0L
                                    if (at > 0L) {
                                        Text(
                                            ChatWords.time(at),
                                            style = KodosiType.caption,
                                            color = KodosiTheme.colors.inkFaint
                                        )
                                    }
                                }
                            }
                            val open: (DosiItem) -> Unit = { item ->
                                val place = (item.body["target"] as? JsonObject)
                                if (item.showsOnCanvas) {
                                    if (place?.string("kind") == "file") {
                                        openConfirmed(item, state.canvasShowing(item))
                                    } else {
                                        state.sectionShowing(item, account)?.let {
                                            canvas(it, it.canvas?.shownSection(item.body))
                                        }
                                    }
                                } else {
                                    place?.string("kind")?.let { kind ->
                                        place.string("value")?.let { target(kind, it) }
                                    }
                                }
                            }
                            Box(if (isPerson) Modifier else Modifier.padding(start = 30.dp)) {
                                when (row.kind) {
                                    DosiRow.Kind.FILE -> {
                                        val displayed = row.shown
                                        if (displayed != null) {
                                            val outputs = remember(row.items) {
                                                row.items.mapNotNull {
                                                    it.body.string("output")?.takeIf(String::isNotBlank)
                                                }
                                            }
                                            CanvasResult(
                                                displayed.fileName,
                                                true,
                                                outputs,
                                                hold = { following.on = false },
                                                reveal = isMatchRow
                                            ) {
                                                openConfirmed(row.items.first(), displayed)
                                            }
                                        }
                                    }

                                    DosiRow.Kind.WORK -> DosiWork(
                                        model = model,
                                        rowKey = row.key,
                                        items = row.items,
                                        findTarget = rowTarget,
                                        hold = { following.on = false },
                                        open = open,
                                        openTarget = target
                                    )

                                    DosiRow.Kind.FOOTER -> {
                                        val words = row.footerText
                                        if (words != null && row.footerItemId == lastReplyId) {
                                            MessageKeys(words)
                                        }
                                    }

                                    DosiRow.Kind.ITEM -> {
                                        CompositionLocalProvider(
                                            LocalDraftActions provides drafts,
                                            LocalFindPassage provides passage.takeIf { isMatchRow }
                                        ) {
                                            DosiItemView(
                                                model = model,
                                                item = row.items.first(),
                                                showKeys = row.items.first().id == lastReplyId &&
                                                    row.items.first().id !in deferredFooterIds,
                                                reveal = isMatchRow
                                            ) {
                                                following.on = false
                                            }
                                        }
                                    }
                                }
                            }
                            row.items.forEach { item ->
                                state.snapshot?.asks?.firstOrNull { it.string("item") == item.id }?.let {
                                    val cancellation = it.string("cancellation")
                                    Row {
                                        Text(
                                            cancellation ?: stringResource(R.string.queued_message),
                                            style = KodosiType.footnote,
                                            modifier = Modifier.weight(1f)
                                        )
                                        if (cancellation == null) {
                                            KodosiTextButton(onClick = {
                                                model.dosi.takeBack(item.id)
                                            }) { Text(stringResource(R.string.take_back)) }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                if (pending) {
                    item(key = "thinking") {
                        ProgressCaption(
                            stringResource(R.string.thinking),
                            Modifier.animateItem(fade(), snappy(), fade())
                        )
                    }
                }
                items(queued, key = { it.string("id").orEmpty() }) { waiting ->
                    Row(Modifier.animateItem(fade(), snappy(), fade())) {
                        DosiMessage(waiting, KodosiTheme.colors.ground, Modifier.weight(1f))
                        KodosiTextButton(onClick = {
                            waiting.string("id")?.let(model.dosi::takeBack)
                        }) { Text(stringResource(R.string.take_back)) }
                    }
                }
                item(key = "tail") { Spacer(Modifier.height(1.dp)) }
            }
        }
        if (!finding && !compactIme()) {
            LatestKey(following, scroll, end, Modifier.align(Alignment.CenterHorizontally))
        }
        if (shown != null) WindowControls(model, shown, microphoneBusy = talking)
        val reachable = computer != null && account.online && computer.device in account.onlineHosts &&
            (attachments.attached.isEmpty() || shown?.isConnected == true)
        Unfolding(computers.isNotEmpty() && (computers.size > 1 || !reachable)) {
            Box(Modifier.fillMaxWidth().padding(horizontal = 12.dp)) {
                KodosiButton(
                    { choosing = true },
                    kind = ButtonKind.SECONDARY,
                    size = ButtonSize.SMALL,
                    enabled = !talking && !draft.sending
                ) {
                    AppIcon(if (reachable || computer == null) AppSymbol.COMPUTER else AppSymbol.OFFLINE)
                    Spacer(Modifier.width(6.dp))
                    Text(
                        when {
                            computer == null -> stringResource(R.string.share_choose_computer)
                            reachable -> computer.name
                            else -> "${computer.name} · ${stringResource(R.string.not_connected)}"
                        },
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.weight(1f, fill = false)
                    )
                    if (computers.size > 1 || computer == null) {
                        Spacer(Modifier.width(6.dp))
                        AppIcon(AppSymbol.CHEVRONS, tint = KodosiTheme.colors.inkFaint)
                    }
                }
                KodosiMenu(choosing, onDismissRequest = { choosing = false }) {
                    computers.forEach { option ->
                        KodosiMenuItem(text = { Text(option.name) }, onClick = {
                            model.dosi.pick(option.device)
                            choosing = false
                        })
                    }
                }
            }
        }
        val connection = Modifier.fillMaxWidth().padding(horizontal = 12.dp)
        val problem = state.snapshot?.syncProblem
        when {
            !account.online -> OfflineNote(model.account::retryConnection, connection)

            problem != null -> ErrorNote(problem, connection) {
                KodosiTextButton(onClick = model.account::retryConnection) { Text(stringResource(R.string.try_again)) }
            }

            state.snapshot?.state == "connecting" -> Row(connection, verticalAlignment = Alignment.CenterVertically) {
                ProgressCaption(stringResource(R.string.connecting), Modifier.weight(1f))
                KodosiTextButton(onClick = model.account::retryConnection) { Text(stringResource(R.string.try_again)) }
            }
        }
        Unfolding(attachments.refusal ?: draft.failure) { ErrorNote(it, Modifier.padding(horizontal = 12.dp)) }
        TalkNoteLine(talk.note, startTalk) { talk.note = null }
        val showNotificationNote = talking &&
            (!notificationPermission.granted || !notificationsEnabled) &&
            !dismissedNotificationNote
        Unfolding(showNotificationNote) {
            Row(
                Modifier.fillMaxWidth().padding(start = 16.dp, end = 4.dp, top = 4.dp)
                    .semantics { liveRegion = LiveRegionMode.Polite },
                verticalAlignment = Alignment.CenterVertically
            ) {
                Text(
                    stringResource(R.string.dosi_talk_notifications_off),
                    style = KodosiType.footnote,
                    color = KodosiTheme.colors.inkMuted,
                    modifier = Modifier.weight(1f)
                )
                val canAsk = !notificationPermission.granted && !notificationPermission.permanentlyDenied
                KodosiTextButton(onClick = {
                    if (!notificationPermission.granted) {
                        model.preferences.notificationPermissionAsked()
                        notificationPermission.request(openSettingsOnSilentReject = true)
                    } else {
                        notificationPermission.openSettings()
                    }
                }) {
                    Text(stringResource(if (canAsk) R.string.permission_allow else R.string.open_settings))
                }
                ActionIcon(
                    AppSymbol.CLOSE,
                    R.string.close,
                    { dismissedNotificationNote = true },
                    face = 24.dp
                )
            }
        }
        if (composing && !talking && !finding && !draft.sending && computer != null && state.connected &&
            state.questions.isEmpty()
        ) {
            DosiMentions(model, draft.words)
        }
        AnimatedContent(
            talking,
            transitionSpec = {
                fadeIn(fading) togetherWith fadeOut(fading) using SizeTransform(clip = false) { _, _ -> sizing }
            },
            label = "talk bar"
        ) { inTalk ->
            if (inTalk) {
                DosiTalkBar(
                    talk.shown.takeIf { talk.phase == DosiTalk.Phase.ON },
                    { talk.level },
                    state.mood(),
                    talk.usingSoniox,
                    talk::end
                )
            } else {
                MessageComposer(
                    draft.words,
                    draft.sending,
                    focusRequester = composer,
                    placeholder = stringResource(R.string.ask_dosi),
                    stop = (model.dosi::stop).takeIf { state.busy },
                    interaction = typing,
                    leading = {
                        Box(Modifier.size(44.dp), Alignment.Center) {
                            DosiFace(state.mood(listening = composing), 24.dp)
                        }
                    },
                    send = {
                        if (!model.lock.locked.value && model.dosi.draft === draft) {
                            model.dosi.submit(model.account.state.value)
                            if (compact) {
                                focus.clearFocus()
                                keyboard?.hide()
                            }
                        }
                    },
                    attachments = attachments.composer(
                        enabled = !draft.sending,
                        sendable = attachments.attached.isNotEmpty(),
                        ready = attachments.preparing == 0 && model.dosi.canSubmit(account)
                    ),
                    talk = {
                        focus.clearFocus()
                        keyboard?.hide()
                        startTalk()
                    }.takeIf { canTalk }
                )
            }
        }
    }
    if (renewing) {
        ConfirmDialog(
            stringResource(R.string.new_chat_title),
            stringResource(R.string.new_chat_message),
            stringResource(R.string.new_chat),
            { renewing = false },
            {
                scope.launch(start = CoroutineStart.UNDISPATCHED) {
                    model.runAction {
                        model.dosi.renew()
                        renewing = false
                    }
                }
            }
        )
    }
}

@Composable
private fun DosiWelcome(mood: DosiMood, enabled: Boolean, ask: (String) -> Unit) {
    Column(
        Modifier.padding(24.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(14.dp)
    ) {
        DosiFace(mood, 58.dp)
        Text(
            stringResource(R.string.dosi_welcome),
            style = KodosiType.subhead,
            color = KodosiTheme.colors.inkMuted,
            textAlign = TextAlign.Center
        )
        Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(6.dp)) {
            for (words in listOf(R.string.dosi_ask_needs_me, R.string.dosi_ask_projects, R.string.dosi_ask_finished)) {
                val asked = stringResource(words)
                KodosiButton(
                    asked,
                    { ask(asked) },
                    kind = ButtonKind.SECONDARY,
                    size = ButtonSize.SMALL,
                    enabled = enabled
                )
            }
        }
    }
}

@Composable
private fun DosiMentions(model: AppModel, draft: TextFieldState) {
    if (!draft.selection.collapsed) return
    val query = ChatMentionMatch.query(draft.text, draft.selection.end) ?: return
    val catalog by model.sessions.state.collectAsStateWithLifecycle()
    val peers = remember(catalog.sessions) { catalog.sessions.mapNotNull(RuntimeSession::dosiMention) }
    val matches = remember(peers, query) { ChatMentionMatch.peers(peers, query) }
    if (matches.isNotEmpty()) {
        ChatPeerList(
            matches,
            pick = { peer ->
                if (model.sessions.session(peer.terminal)?.dosiMention() == peer) ChatMentionMatch.complete(draft, peer)
            },
            modifier = Modifier.padding(horizontal = 10.dp)
        )
    }
}

internal fun RuntimeSession.dosiMention(): ChatPeer? {
    if (hidden || dosi || stopped || status != RuntimeSession.Status.RUNNING || !canOpen || !agent.isAgent) return null
    return ChatPeer(id, name, program.orEmpty(), hostName.orEmpty())
}

@Composable
private fun LinksOf(computer: String?, content: @Composable () -> Unit) {
    val links = LocalLinkOpener.current
    val opener = remember(links, computer) { LinkOpener { address, _ -> links.open(address, computer) } }
    CompositionLocalProvider(LocalLinkOpener provides opener, content = content)
}

@Composable
private fun DosiMessage(body: JsonObject, fill: Color, modifier: Modifier) {
    val files = remember(body) { body.objects("attachments").mapNotNull { it.string("name")?.let(::ChatFile) } }
    Column(modifier, verticalArrangement = Arrangement.spacedBy(4.dp)) {
        if (files.isNotEmpty()) FileTiles(files, fill)
        body.string("text")?.takeIf { it.isNotEmpty() }?.let { PersonWords(it, emptyList(), fill) }
    }
}

@Composable
private fun DosiItemView(
    model: AppModel,
    item: DosiItem,
    showKeys: Boolean = false,
    reveal: Boolean = false,
    hold: () -> Unit
) {
    val colors = KodosiTheme.colors
    val body = item.body
    val kind = body.string("kind")
    when (kind) {
        "person" -> Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
            Spacer(Modifier.width(48.dp))
            Box(Modifier.weight(1f), contentAlignment = Alignment.CenterEnd) {
                val shape = RoundedCornerShape(topStart = 14.dp, topEnd = 14.dp, bottomStart = 14.dp, bottomEnd = 4.dp)
                MessageActions(body.string("text").orEmpty(), hold) {
                    DosiMessage(
                        body,
                        colors.lifted,
                        Modifier.raised(colors, shape, fill = colors.lifted)
                            .padding(horizontal = 12.dp, vertical = 8.dp)
                    )
                }
            }
        }

        "text" -> body.string("text")?.let {
            val live = body.flag("live")
            val writing = if (live) model.dosi.writing(item.id) else null
            Column {
                MessageActions(it, hold, live = live) { ChatProse(it, live = live, writing = writing) }
                if (showKeys && !live && it.isNotEmpty()) MessageKeys(it)
            }
        }

        "notice" -> DosiNoticeView(body.string("tone").orEmpty(), body.string("text"))

        "reasoning" -> Reasoning(
            item.id,
            body.string("text").orEmpty(),
            body.flag("live"),
            hold,
            body.number("seconds"),
            reveal = reveal,
            writing = if (body.flag("live")) model.dosi.writing(item.id) else null
        )

        "question" -> Column(
            Modifier.fillMaxWidth()
                .raised(colors, RoundedCornerShape(Radius.lg), elevation = Elevation.LIFTED)
                .padding(horizontal = 12.dp, vertical = 11.dp),
            verticalArrangement = Arrangement.spacedBy(9.dp)
        ) { DosiQuestion(model, item) }
    }
}

@Composable
private fun DosiQuestion(model: AppModel, item: DosiItem) {
    val body = item.body
    var choices by rememberSaveable(item.id) { mutableStateOf<Set<String>>(emptySet()) }
    val own = rememberSaveable(item.id, saver = TextFieldState.Saver) { TextFieldState() }
    var sending by remember { mutableStateOf(false) }
    val scope = rememberCoroutineScope()
    val answer: (List<String>) -> Unit = { values ->
        sending = true
        scope.launch(start = CoroutineStart.UNDISPATCHED) {
            try {
                model.runAction { model.dosi.answer(item, values) }
            } finally {
                sending = false
            }
        }
    }
    Text(body.string("question").orEmpty(), style = KodosiType.subhead, color = KodosiTheme.colors.ink)
    FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        body.strings("options").forEach { option ->
            KodosiButton(
                option,
                onClick = {
                    if (body.flag("multiple")) {
                        choices = if (option in choices) choices - option else choices + option
                    } else {
                        answer(listOf(option))
                    }
                },
                kind = if (option in choices) ButtonKind.TINTED else ButtonKind.SECONDARY,
                size = ButtonSize.SMALL,
                enabled = !sending
            )
        }
    }
    Row(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
        KodosiField(
            own,
            modifier = Modifier.weight(1f),
            placeholder = stringResource(R.string.your_answer),
            lineLimits = TextFieldLineLimits.SingleLine,
            enabled = !sending,
            compact = true,
            textStyle = KodosiType.footnote
        )
        if (body.flag("multiple") || own.text.isNotBlank()) {
            val values = body.strings("options").filter(choices::contains) +
                listOfNotNull(own.text.toString().trim().takeIf(String::isNotEmpty))
            KodosiButton(
                stringResource(R.string.send),
                { answer(values) },
                size = ButtonSize.SMALL,
                enabled = !sending && values.isNotEmpty()
            )
        }
    }
}
