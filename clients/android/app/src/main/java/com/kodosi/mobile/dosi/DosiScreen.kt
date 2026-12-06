package com.kodosi.mobile.dosi

import android.Manifest
import androidx.activity.compose.LocalActivity
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.SizeTransform
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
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
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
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
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.canvas.CanvasNotice
import com.kodosi.mobile.chat.ChatFile
import com.kodosi.mobile.chat.ChatProse
import com.kodosi.mobile.chat.DraftThumbnailSide
import com.kodosi.mobile.chat.FileTiles
import com.kodosi.mobile.chat.PersonWords
import com.kodosi.mobile.chat.TalkNote
import com.kodosi.mobile.chat.TalkNoteLine
import com.kodosi.mobile.chat.rememberDockAttachments
import com.kodosi.mobile.chat.rememberTalkStart
import com.kodosi.mobile.runtime.flag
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
import com.kodosi.mobile.ui.PageHeader
import com.kodosi.mobile.ui.ProgressCaption
import com.kodosi.mobile.ui.Radius
import com.kodosi.mobile.ui.SelectableWords
import com.kodosi.mobile.ui.Unfolding
import com.kodosi.mobile.ui.fade
import com.kodosi.mobile.ui.notificationSettingsIntent
import com.kodosi.mobile.ui.paperEdge
import com.kodosi.mobile.ui.raised
import com.kodosi.mobile.ui.rememberEndFollowing
import com.kodosi.mobile.ui.rememberRuntimePermission
import com.kodosi.mobile.ui.snappy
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
    val computer = state.computer(account)
    val shown = state.canvas(account)
    val news by model.canvas.news.collectAsStateWithLifecycle()
    var choosing by remember { mutableStateOf(false) }
    var renewing by remember { mutableStateOf(false) }
    val draft = model.dosi.draft
    val attachments = rememberDockAttachments(draft.attachments, draft.scope)
    val composer = remember { FocusRequester() }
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
    val talk = model.dosiTalk
    val talking = talk.phase != DosiTalk.Phase.OFF
    val incoming = model.sharedDraft?.takeIf { it.account == account.userId }
    val side = with(LocalDensity.current) { DraftThumbnailSide.roundToPx() }
    if (incoming != null && visible && !talking && !draft.sending) {
        if (draft.occupied) {
            ConfirmDialog(
                stringResource(R.string.dosi_share_merge_title),
                stringResource(R.string.dosi_share_merge_message),
                stringResource(R.string.dosi_share_add),
                { model.dismissShare(incoming) },
                { model.takeShare(incoming, side, addToDraft = true) }
            )
        } else {
            LaunchedEffect(incoming) { model.takeShare(incoming, side, addToDraft = false) }
        }
    }
    LaunchedEffect(talking) {
        if (!talking) dismissedNotificationNote = false
    }
    val canTalk = talk.available && computer != null && state.connected
    val startTalk = rememberTalkStart({ talk.permitted }, { talk.note = TalkNote.MICROPHONE }) {
        computer?.let { talk.start(it, model.talkNames()) }
    }
    val talkWanted by model.talkWanted.collectAsStateWithLifecycle()
    LaunchedEffect(talkWanted, canTalk, visible) {
        if (talkWanted && canTalk && visible) {
            model.talkWanted.value = false
            if (!talking) startTalk()
        }
    }
    val focus = LocalFocusManager.current
    val keyboard = LocalSoftwareKeyboardController.current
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
    SideEffect { if (talking && !canTalk) talk.end() }
    val fading = fade<Float>()
    val sizing = snappy<IntSize>()
    val rows = remember(state.items) { dosiRows(state.items) }
    val queued = state.snapshot?.queued.orEmpty()
    val end = rows.size + queued.size + 1
    val following = rememberEndFollowing(scroll, end)
    LaunchedEffect(state.items.lastOrNull()?.id, state.busy, visible) {
        if (visible) model.dosi.see()
    }
    Column(Modifier.fillMaxSize().imePadding()) {
        PageHeader(stringResource(R.string.dosi), back, actions = {
            if (state.busy) ActionIcon(AppSymbol.STOP, R.string.stop, model.dosi::stop, solid = true)
            if (shown?.canvas != null) ActionIcon(AppSymbol.CANVAS, R.string.canvas, { canvas(shown, null) })
            ActionIcon(AppSymbol.COMPOSE, R.string.new_chat, { renewing = true }, enabled = state.connected)
        })
        shown?.let { session ->
            news[session.id]?.let { key ->
                CanvasNotice(session, key, open = { canvas(session, key) }, dismiss = { model.canvas.saw(session) })
            }
        }
        Box(Modifier.weight(1f)) {
            LazyColumn(
                state = scroll,
                modifier = Modifier.fillMaxSize().nestedScroll(following),
                contentPadding = androidx.compose.foundation.layout.PaddingValues(16.dp),
                verticalArrangement = Arrangement.spacedBy(14.dp)
            ) {
                item {
                    if (state.earlier) {
                        KodosiTextButton(onClick = { scope.launch { model.runAction { model.dosi.earlier() } } }) {
                            Text(stringResource(R.string.load_older))
                        }
                    }
                }
                if (state.snapshot != null && state.items.isEmpty()) {
                    item(key = "empty") {
                        Box(Modifier.animateItem(fade(), snappy(), fade())) {
                            EmptyState(
                                stringResource(if (computer == null) R.string.no_computer else R.string.ask_dosi),
                                stringResource(
                                    if (computer ==
                                        null
                                    ) {
                                        R.string.no_computer_message
                                    } else {
                                        R.string.dosi_empty_message
                                    }
                                ),
                                AppSymbol.DOSI
                            )
                        }
                    }
                }
                items(rows, key = { it.key }) { row ->
                    LinksOf(row.items.first().computer) {
                        Column(Modifier.animateItem(fade(), snappy(), fade())) {
                            val open: (DosiItem) -> Unit = { item ->
                                val place = (item.body["target"] as? JsonObject)
                                if (item.showsOnCanvas) {
                                    state.canvasShowing(item, account)?.let {
                                        canvas(it, it.canvas?.shownBy(item.body))
                                    }
                                } else {
                                    place?.string("kind")?.let { kind ->
                                        place.string("value")?.let { target(kind, it) }
                                    }
                                }
                            }
                            if (row.steps) DosiSteps(row, open) else DosiItemView(model, row.items.first())
                            row.items.forEach { item ->
                                state.snapshot?.asks?.firstOrNull { it.string("item") == item.id }?.let {
                                    Row {
                                        Text(
                                            stringResource(R.string.queued_message),
                                            style = KodosiType.footnote,
                                            modifier = Modifier.weight(1f)
                                        )
                                        KodosiTextButton(onClick = {
                                            model.dosi.takeBack(item.id)
                                        }) { Text(stringResource(R.string.take_back)) }
                                    }
                                }
                            }
                        }
                    }
                }
                if (state.busy &&
                    state.items.lastOrNull()?.body?.flag("live") != true
                ) {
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
            }
            LatestKey(following, scroll, end, Modifier.align(Alignment.BottomCenter))
        }
        computer?.let { chosen ->
            val reachable = account.online && chosen.device in account.onlineHosts &&
                (attachments.attached.isEmpty() || shown?.isConnected == true)
            Row(Modifier.fillMaxWidth().padding(horizontal = 12.dp)) {
                KodosiTextButton(onClick = { choosing = true }) {
                    Text(
                        if (reachable) chosen.name else "${chosen.name} · ${stringResource(R.string.not_connected)}"
                    )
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
        AnimatedContent(
            talking,
            transitionSpec = {
                fadeIn(fading) togetherWith fadeOut(fading) using SizeTransform(clip = false) { _, _ -> sizing }
            },
            label = "talk bar"
        ) { inTalk ->
            if (inTalk) {
                DosiTalkBar(talk.shown.takeIf { talk.phase == DosiTalk.Phase.ON }, talk.level, talk::end)
            } else {
                MessageComposer(
                    draft.words,
                    draft.sending,
                    focusRequester = composer,
                    send = {
                        if (!model.lock.locked.value && model.dosi.draft === draft) {
                            model.dosi.submit(model.account.state.value)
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
                scope.launch {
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
private fun LinksOf(computer: String?, content: @Composable () -> Unit) {
    val links = LocalLinkOpener.current
    val opener = remember(links, computer) { LinkOpener { address, _ -> links.open(address, computer) } }
    CompositionLocalProvider(LocalLinkOpener provides opener, content = content)
}

@Composable
private fun DosiSteps(row: DosiRow, open: (DosiItem) -> Unit) {
    if (row.items.size == 1) {
        DosiStep(row.items.first(), open)
        return
    }
    var shown by remember(row.key) { mutableStateOf(false) }
    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        KodosiTextButton(
            onClick = { shown = !shown },
            modifier = Modifier.background(KodosiTheme.colors.sheet, RoundedCornerShape(50))
        ) {
            AppIcon(
                if (row.items.any { it.body.string("status") == "running" }) AppSymbol.DOSI else AppSymbol.CHECK,
                Modifier.size(12.dp)
            )
            Text(row.line, modifier = Modifier.padding(start = 7.dp), maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
        if (shown) row.items.forEach { DosiStep(it, open) }
    }
}

@Composable
private fun DosiStep(item: DosiItem, open: (DosiItem) -> Unit) {
    val body = item.body
    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        KodosiTextButton(
            onClick = { open(item) },
            modifier = Modifier.background(KodosiTheme.colors.sheet, RoundedCornerShape(50))
        ) {
            AppIcon(
                if (body.string("status") == "running") AppSymbol.DOSI else AppSymbol.CHECK,
                Modifier.size(12.dp)
            )
            Text(item.stepName, modifier = Modifier.padding(start = 7.dp))
        }
        body.string("output")?.takeIf { it.isNotBlank() }?.let { output ->
            var expanded by remember { mutableStateOf(false) }
            KodosiTextButton(onClick = { expanded = !expanded }) { Text(stringResource(R.string.result)) }
            if (expanded) SelectableWords(output)
        }
    }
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
private fun DosiItemView(model: AppModel, item: DosiItem) {
    val colors = KodosiTheme.colors
    val body = item.body
    val kind = body.string("kind")
    when (kind) {
        "person" -> Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
            Spacer(Modifier.width(48.dp))
            Box(Modifier.weight(1f), contentAlignment = Alignment.CenterEnd) {
                val shape = RoundedCornerShape(topStart = 14.dp, topEnd = 14.dp, bottomStart = 14.dp, bottomEnd = 4.dp)
                SelectionContainer {
                    DosiMessage(
                        body,
                        colors.accentSoft,
                        Modifier.background(colors.accentSoft, shape).paperEdge(colors, shape)
                            .padding(horizontal = 12.dp, vertical = 8.dp)
                    )
                }
            }
        }

        "text" -> body.string("text")?.let { SelectionContainer { ChatProse(it, live = body.flag("live")) } }

        "notice" ->
            if (body.string("tone") == "fresh") {
                Text(stringResource(R.string.dosi_fresh_start), style = KodosiType.caption, color = colors.inkFaint)
            } else {
                body.string("text")?.let { SelectableWords(it) }
            }

        "reasoning" -> {
            var expanded by remember { mutableStateOf(false) }
            Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                KodosiTextButton(onClick = { expanded = !expanded }) { Text(stringResource(R.string.thinking)) }
                if (expanded) SelectableWords(body.string("text").orEmpty())
            }
        }

        "question" -> {
            val answered = body["answer"]?.toString()?.takeIf { it != "null" } != null
            Column(
                if (answered) {
                    Modifier
                } else {
                    Modifier.fillMaxWidth()
                        .raised(colors, RoundedCornerShape(Radius.lg), elevation = Elevation.LIFTED)
                        .padding(horizontal = 12.dp, vertical = 11.dp)
                },
                verticalArrangement = Arrangement.spacedBy(9.dp)
            ) { DosiQuestion(model, item) }
        }
    }
}

@Composable
private fun DosiQuestion(model: AppModel, item: DosiItem) {
    val body = item.body
    var choices by rememberSaveable(item.id) { mutableStateOf<Set<String>>(emptySet()) }
    val own = rememberSaveable(item.id, saver = TextFieldState.Saver) { TextFieldState() }
    var sending by remember { mutableStateOf(false) }
    val answered = body["answer"]?.toString()?.takeIf { it != "null" } != null
    val scope = rememberCoroutineScope()
    if (answered) {
        Row(
            Modifier.background(
                KodosiTheme.colors.sheet,
                RoundedCornerShape(50)
            ).padding(horizontal = 10.dp, vertical = 4.dp),
            horizontalArrangement = Arrangement.spacedBy(7.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            AppIcon(AppSymbol.CHECK, Modifier.size(10.dp), tint = KodosiTheme.colors.ready)
            Text(
                body.strings("answer").joinToString(", "),
                style = KodosiType.caption,
                color = KodosiTheme.colors.inkMuted
            )
        }
    } else {
        val answer: (List<String>) -> Unit = { values ->
            sending = true
            scope.launch {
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
}
