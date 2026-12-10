package com.kodosi.mobile.sessions

import androidx.annotation.StringRes
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsFocusedAsState
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.InputTransformation
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.ModalBottomSheetProperties
import androidx.compose.material3.SheetValue
import androidx.compose.material3.Text
import androidx.compose.material3.rememberBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.machines.computerSymbol
import com.kodosi.mobile.runtime.Refused
import com.kodosi.mobile.runtime.number
import com.kodosi.mobile.runtime.objects
import com.kodosi.mobile.runtime.string
import com.kodosi.mobile.ui.ActionIcon
import com.kodosi.mobile.ui.AgentMark
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.ButtonKind
import com.kodosi.mobile.ui.ButtonSize
import com.kodosi.mobile.ui.CheckRow
import com.kodosi.mobile.ui.EmptyState
import com.kodosi.mobile.ui.ErrorNote
import com.kodosi.mobile.ui.IconTile
import com.kodosi.mobile.ui.KodosiButton
import com.kodosi.mobile.ui.KodosiDialog
import com.kodosi.mobile.ui.KodosiSheet
import com.kodosi.mobile.ui.KodosiTextButton
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.ListButton
import com.kodosi.mobile.ui.ListGroup
import com.kodosi.mobile.ui.ListLine
import com.kodosi.mobile.ui.MenuPicker
import com.kodosi.mobile.ui.ProgressCaption
import com.kodosi.mobile.ui.Radius
import com.kodosi.mobile.ui.SwitchRow
import com.kodosi.mobile.ui.TileTint
import com.kodosi.mobile.ui.fade
import com.kodosi.mobile.ui.raised
import com.kodosi.mobile.ui.snappy
import com.kodosi.mobile.ui.terminalTile
import com.kodosi.mobile.ui.tint
import com.kodosi.mobile.ui.well
import java.text.NumberFormat
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonObject

data class NewSessionRequest(val computer: String? = null, val folder: String? = null, val project: String? = null)

private enum class LaunchStep { OFFLINE, NO_COMPUTER, FOLDERS, PROGRAMS }

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun NewSessionSheet(model: AppModel, request: NewSessionRequest, dismiss: () -> Unit, started: (String) -> Unit) {
    val colors = KodosiTheme.colors
    val account by model.account.state.collectAsStateWithLifecycle()
    val catalog by model.sessions.state.collectAsStateWithLifecycle()
    var computer by rememberSaveable {
        mutableStateOf(
            request.computer ?: model.preferences.launchComputer ?: account.computers.firstOrNull()?.deviceId
        )
    }
    val chosen = account.computers.firstOrNull { it.deviceId == computer } ?: account.computers.firstOrNull()
    val launcher = chosen?.let { model.launcher(it.deviceId) }
    val state = launcher?.state?.collectAsStateWithLifecycle()?.value
    val prompt = rememberTextFieldState()
    var folder by rememberSaveable(chosen?.deviceId) {
        mutableStateOf(request.folder ?: chosen?.deviceId?.let(model.preferences::launchFolder))
    }
    var browsing by remember(chosen?.deviceId) { mutableStateOf(false) }
    var busy by remember { mutableStateOf(false) }
    var asking by remember { mutableStateOf(false) }
    var failure by remember { mutableStateOf<String?>(null) }
    var attempt by remember { mutableIntStateOf(0) }
    val scope = rememberCoroutineScope()
    val fading = fade<Float>()
    LaunchedEffect(launcher, attempt, account.online) {
        if (launcher == null || !account.online) return@LaunchedEffect
        failure = null
        try {
            launcher.refresh()
            launcher.folders()
            if (folder == null) folder = launcher.state.value.folders?.recent?.firstOrNull()
            launcher.usage()
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (error: Exception) {
            failure = error.localizedMessage ?: model.words.didNotWork
        }
    }
    KodosiSheet(
        onDismissRequest = { if (!busy) dismiss() },
        sheetState = rememberBottomSheetState(
            initialValue = SheetValue.Hidden,
            enabledValues = setOf(SheetValue.Hidden, SheetValue.Expanded)
        ),
        sheetGesturesEnabled = !busy,
        properties = ModalBottomSheetProperties(shouldDismissOnBackPress = !busy, shouldDismissOnClickOutside = !busy)
    ) {
        Column(Modifier.fillMaxWidth().fillMaxHeight(0.94f).imePadding()) {
            Row(
                Modifier.fillMaxWidth().padding(horizontal = 20.dp, vertical = 8.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(10.dp)
            ) {
                AnimatedContent(
                    browsing,
                    Modifier.weight(1f),
                    transitionSpec = { (fadeIn(fading) togetherWith fadeOut(fading)).using(null) },
                    contentAlignment = Alignment.CenterStart,
                    label = "title"
                ) { folders ->
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(10.dp)
                    ) {
                        if (folders) ActionIcon(AppSymbol.BACK, R.string.back, { browsing = false })
                        Text(
                            stringResource(if (folders) R.string.folder else R.string.new_session),
                            style = KodosiType.title,
                            color = colors.ink
                        )
                    }
                }
                KodosiTextButton(onClick = dismiss, enabled = !busy) { Text(stringResource(R.string.cancel)) }
            }
            val step = when {
                !account.online -> LaunchStep.OFFLINE
                chosen == null || launcher == null || state == null -> LaunchStep.NO_COMPUTER
                browsing -> LaunchStep.FOLDERS
                else -> LaunchStep.PROGRAMS
            }
            AnimatedContent(
                step,
                Modifier.weight(1f),
                transitionSpec = { (fadeIn(fading) togetherWith fadeOut(fading)).using(null) },
                label = "step"
            ) { shown ->
                when {
                    shown == LaunchStep.OFFLINE -> EmptyState(
                        stringResource(R.string.offline),
                        stringResource(R.string.session_opens_when_connection_back),
                        AppSymbol.COMPUTER
                    ) {
                        KodosiButton(stringResource(R.string.try_again), onClick = model.account::retryConnection)
                    }

                    shown == LaunchStep.NO_COMPUTER || chosen == null || launcher == null || state == null ->
                        EmptyState(
                            stringResource(R.string.no_computer),
                            stringResource(R.string.no_computer_message),
                            AppSymbol.COMPUTER
                        ) {
                            account.asleep.forEach { device ->
                                val waking = account.power[device.deviceId]?.waking == true
                                KodosiButton(
                                    stringResource(
                                        if (waking) R.string.waking_named else R.string.wake_named,
                                        device.label
                                    ),
                                    onClick = { model.account.wakeComputer(device.deviceId) },
                                    kind = ButtonKind.SECONDARY,
                                    enabled = !waking
                                )
                            }
                        }

                    shown == LaunchStep.FOLDERS -> FolderChoices(launcher, model, folder, Modifier.fillMaxSize()) {
                        folder = it
                        browsing = false
                    }

                    else -> Column(Modifier.fillMaxSize()) {
                        val agent = state.agents.firstOrNull { it.agent == state.agent }
                        LazyColumn(
                            Modifier.weight(1f).fillMaxWidth().padding(horizontal = 20.dp),
                            verticalArrangement = Arrangement.spacedBy(18.dp)
                        ) {
                            item {
                                Row(
                                    Modifier.horizontalScroll(rememberScrollState()),
                                    horizontalArrangement = Arrangement.spacedBy(8.dp)
                                ) {
                                    ProgramChoice(
                                        AgentKind.SHELL,
                                        state.agent == null,
                                        enabled = state.loaded && !busy
                                    ) {
                                        scope.launch { model.runAction { launcher.chooseAgent(null) } }
                                    }
                                    state.agents.forEach { entry ->
                                        ProgramChoice(
                                            AgentKind.of(entry.agent),
                                            entry.agent == state.agent,
                                            enabled = !busy
                                        ) {
                                            scope.launch { model.runAction { launcher.chooseAgent(entry.agent) } }
                                        }
                                    }
                                }
                            }
                            val modelsPending = !state.modelsLoaded || state.askingModels == agent?.agent
                            if ((!state.loaded || (agent != null && modelsPending)) && failure == null) {
                                item { ProgressCaption(stringResource(R.string.loading)) }
                            }
                            item {
                                ListGroup {
                                    val sleepers = account.asleep.map { device ->
                                        val waking = account.power[device.deviceId]?.waking == true
                                        val name = if (waking) R.string.waking_named else R.string.wake_named
                                        WAKE + device.deviceId to stringResource(name, device.label)
                                    }
                                    MenuPicker(
                                        stringResource(R.string.computer),
                                        chosen.label,
                                        account.computers.map { it.deviceId to it.label } + sleepers,
                                        leading = {
                                            IconTile(
                                                computerSymbol(account.power[chosen.deviceId]?.system),
                                                TileTint.graphite
                                            )
                                        },
                                        enabled = !busy
                                    ) { picked ->
                                        val sleeper = picked.removePrefix(WAKE)
                                        if (sleeper == picked) {
                                            computer = picked
                                        } else if (account.power[sleeper]?.waking != true) {
                                            model.account.wakeComputer(sleeper)
                                        }
                                    }
                                    ListButton(onClick = { browsing = true }, enabled = !busy) {
                                        val place = folder?.let { state.folders?.shown(it) ?: it } ?: "~"
                                        ListLine(
                                            stringResource(R.string.folder),
                                            Modifier.semantics { stateDescription = place },
                                            leading = { IconTile(AppSymbol.FOLDER, TileTint.teal) }
                                        ) {
                                            Text(
                                                folder?.let { state.folders?.name(it) ?: lastName(it) } ?: "~",
                                                style = KodosiType.body,
                                                color = colors.inkMuted,
                                                maxLines = 1,
                                                overflow = TextOverflow.MiddleEllipsis
                                            )
                                            AppIcon(AppSymbol.FORWARD, Modifier.size(11.dp), tint = colors.inkFaint)
                                        }
                                    }
                                    LauncherOptions(launcher, state, model, !busy)
                                }
                            }
                            failure?.let { error ->
                                item {
                                    Column {
                                        ErrorNote(error)
                                        KodosiTextButton(onClick = { attempt++ }) {
                                            Text(stringResource(R.string.try_again))
                                        }
                                    }
                                }
                            }
                        }
                        val startTitle = if (agent == null) {
                            stringResource(R.string.open_terminal)
                        } else {
                            stringResource(R.string.start_agent, agentLabel(AgentKind.of(agent.agent)))
                        }
                        fun begin(chat: Boolean? = null, everyAgent: Boolean = false) {
                            busy = true
                            failure = null
                            if (chat != null && everyAgent) {
                                scope.launch { model.runAction { launcher.chooseView(chat) } }
                            }
                            scope.launch {
                                try {
                                    launcher.start(
                                        folder,
                                        prompt.text.toString(),
                                        request.project,
                                        chat
                                    )?.let { id ->
                                        model.preferences.launched(launcher.computer, folder)
                                        dismiss()
                                        started(id)
                                    }
                                } catch (cancelled: CancellationException) {
                                    throw cancelled
                                } catch (_: Refused) {
                                } catch (error: Exception) {
                                    failure = error.localizedMessage
                                } finally {
                                    busy = false
                                }
                            }
                        }
                        if (agent != null) {
                            val known = catalog.sessions.firstOrNull { it.hostDeviceId == chosen.deviceId }
                            Box(Modifier.padding(start = 20.dp, end = 20.dp, top = 8.dp)) {
                                FirstPrompt(prompt, !busy, shownLook(known?.look ?: TerminalLook.DARK))
                            }
                        }
                        KodosiButton(
                            if (busy) stringResource(R.string.working) else startTitle,
                            onClick = { if (state.asksForView) asking = true else begin() },
                            enabled = !busy && state.loaded && (agent == null || state.modelsLoaded),
                            size = ButtonSize.LARGE,
                            modifier = Modifier.fillMaxWidth().padding(horizontal = 20.dp, vertical = 12.dp)
                        )
                        if (asking && agent != null) {
                            ViewQuestion(
                                agent,
                                chat = state.pick?.chat == true,
                                dismiss = { asking = false }
                            ) { chat, everyAgent ->
                                asking = false
                                begin(chat, everyAgent)
                            }
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun ProgramChoice(kind: AgentKind, selected: Boolean, enabled: Boolean, choose: () -> Unit) {
    val colors = KodosiTheme.colors
    val interaction = remember { MutableInteractionSource() }
    val pressed by interaction.collectIsPressedAsState()
    val focused by interaction.collectIsFocusedAsState()
    val scale by animateFloatAsState(
        if (pressed) 0.97f else 1f,
        snappy(),
        label = "program press"
    )
    Row(
        Modifier.semantics { this.selected = selected }
            .clickable(interaction, indication = null, enabled = enabled, role = Role.RadioButton, onClick = choose)
            .graphicsLayer {
                scaleX = scale
                scaleY = scale
                alpha = if (enabled) 1f else 0.5f
            }
            .then(
                if (selected) {
                    Modifier.raised(colors, CircleShape, fill = colors.lifted)
                } else {
                    Modifier.well(colors, CircleShape)
                }
            )
            .border(1.5.dp, if (focused) colors.accentStrong else Color.Transparent, CircleShape)
            .defaultMinSize(minHeight = 38.dp).padding(start = 8.dp, end = 13.dp, top = 4.dp, bottom = 4.dp),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        AgentMark(kind, 22.dp)
        Text(agentLabel(kind), style = KodosiType.subhead, color = if (selected) colors.ink else colors.inkMuted)
        if (selected) AppIcon(AppSymbol.CHECK, Modifier.size(10.dp), tint = colors.accentStrong)
    }
}

@Composable
private fun ViewQuestion(
    agent: AgentInfo,
    chat: Boolean,
    dismiss: () -> Unit,
    pick: (chat: Boolean, everyAgent: Boolean) -> Unit
) {
    var everyAgent by remember { mutableStateOf(true) }
    KodosiDialog(
        onDismissRequest = dismiss,
        title = { Text(stringResource(R.string.view_question)) },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Text(stringResource(R.string.view_question_message, agentLabel(AgentKind.of(agent.agent))))
                ViewChoice(
                    AppSymbol.TERMINAL,
                    stringResource(R.string.terminal),
                    stringResource(openingDetail(agent.ownChat, chat = false)),
                    suggested = !chat
                ) { pick(false, everyAgent) }
                ViewChoice(
                    AppSymbol.CHAT,
                    stringResource(R.string.chat),
                    stringResource(openingDetail(agent.ownChat, chat = true)),
                    suggested = chat
                ) { pick(true, everyAgent) }
                CheckRow(stringResource(R.string.view_every_agent), everyAgent, { everyAgent = it })
                Text(
                    stringResource(R.string.view_change_later),
                    style = KodosiType.footnote,
                    color = KodosiTheme.colors.inkFaint
                )
            }
        },
        confirmButton = { KodosiTextButton(onClick = dismiss) { Text(stringResource(R.string.cancel)) } }
    )
}

@Composable
private fun ViewChoice(symbol: AppSymbol, title: String, detail: String, suggested: Boolean, choose: () -> Unit) {
    KodosiButton(
        choose,
        Modifier.fillMaxWidth().semantics { selected = suggested },
        kind = if (suggested) ButtonKind.PRIMARY else ButtonKind.SECONDARY,
        size = ButtonSize.LARGE
    ) {
        val ink = LocalContentColor.current
        AppIcon(symbol, tint = ink)
        Column(
            Modifier.weight(1f).padding(start = 12.dp, top = 4.dp, bottom = 4.dp),
            verticalArrangement = Arrangement.spacedBy(2.dp)
        ) {
            Text(title)
            Text(detail, style = KodosiType.footnote, color = ink.copy(alpha = 0.8f))
        }
    }
}

@Composable
internal fun FirstPrompt(prompt: TextFieldState, enabled: Boolean, look: TerminalLook) {
    val ground = KodosiTheme.colors
    KodosiTheme(dark = look == TerminalLook.DARK) {
        val colors = KodosiTheme.colors
        val focus = LocalFocusManager.current
        val label = stringResource(R.string.first_prompt)
        Row(
            Modifier.fillMaxWidth().terminalTile(ground, Radius.lg, look = colors).padding(14.dp),
            horizontalArrangement = Arrangement.spacedBy(8.dp)
        ) {
            Text("\u276f", style = KodosiType.mono, color = colors.accent)
            BasicTextField(
                prompt,
                enabled = enabled,
                inputTransformation = LineBreaksAsSpaces,
                lineLimits = TextFieldLineLimits.MultiLine(maxHeightInLines = 6),
                textStyle = KodosiType.mono.copy(color = colors.ink),
                cursorBrush = SolidColor(colors.accent),
                keyboardOptions = KeyboardOptions(autoCorrectEnabled = false, imeAction = ImeAction.Done),
                onKeyboardAction = { focus.clearFocus() },
                modifier = Modifier.weight(1f)
                    .onPreviewKeyEvent { event ->
                        val enter = event.key == Key.Enter || event.key == Key.NumPadEnter
                        if (enter && event.type == KeyEventType.KeyDown) focus.clearFocus()
                        enter
                    }
                    .semantics { contentDescription = label },
                decorator = { input ->
                    Box {
                        if (prompt.text.isEmpty()) {
                            Text(
                                stringResource(R.string.type_task),
                                style = KodosiType.mono,
                                color = colors.inkFaint
                            )
                        }
                        input()
                    }
                }
            )
        }
    }
}

private val LineBreaksAsSpaces = InputTransformation {
    for (index in 0 until length) {
        if (charAt(index) == '\n' || charAt(index) == '\r') replace(index, index + 1, " ")
    }
}

@Composable
private fun LauncherOptions(launcher: Launcher, state: LauncherState, model: AppModel, enabled: Boolean) {
    val agent = state.agents.firstOrNull { it.agent == state.agent } ?: return
    val pick = state.pick ?: AgentPick(agent.agent)
    val scope = rememberCoroutineScope()
    if (agent.accounts.size > 1) {
        MenuPicker(
            stringResource(R.string.account),
            agent.accounts.firstOrNull { it.name == pick.account }?.let { it.identity ?: it.name }
                ?: agent.accounts.firstOrNull()?.let { it.identity ?: it.name }.orEmpty(),
            agent.accounts.map { it.name to (it.identity ?: it.name) },
            leading = {
                AgentMark(
                    AgentKind.of(agent.agent),
                    28.dp,
                    account = agent.accounts.indexOfFirst { it.name == pick.account }.coerceAtLeast(0)
                )
            },
            enabled = enabled
        ) {
            scope.launch { model.runAction { launcher.choose(pick.copy(account = it)) } }
        }
    }
    if (state.models.isNotEmpty() || pick.model != null || (state.modelsLoaded && !state.modelsListed)) {
        val askModels: () -> Unit = { scope.launch { model.runAction { launcher.models(agent.agent, ask = true) } } }
        MenuPicker(
            stringResource(R.string.model),
            state.models.firstOrNull { it.id == pick.model }?.label ?: stringResource(R.string.default_value),
            listOf("" to stringResource(R.string.default_value)) + state.models.map { it.id to it.label },
            leading = { IconTile(AppSymbol.SPARKLE, AgentKind.of(agent.agent).tint()) },
            enabled = enabled,
            onOpen = askModels.takeIf { !state.modelsListed }
        ) {
            val change = pick.copy(model = it.ifBlank { null }, effort = null, context = null)
            scope.launch { model.runAction { launcher.choose(change) } }
        }
    }
    val efforts = state.levels
    val chat = agent.chat && pick.chat
    val permissions = pick.permissions?.takeIf(agent.permissions::contains) ?: agent.defaultPermissions
    val output = pick.output?.takeIf(agent.outputs::contains) ?: agent.defaultOutput
    val outputs = if (chat && agent.ownChat) emptyList() else agent.outputs
    val context = state.contexts.firstOrNull { it.id == state.contextId }
    val rare = listOf(
        efforts.isNotEmpty(),
        state.contexts.isNotEmpty(),
        agent.fast,
        agent.chat,
        agent.permissions.size > 1,
        outputs.isNotEmpty()
    ).count { it }
    var more by rememberSaveable(agent.agent) { mutableStateOf(false) }
    if (rare > 1) {
        val chosen = listOfNotNull(
            pick.effort?.takeIf(efforts::contains)?.let { effortLabel(it) },
            context?.label,
            stringResource(R.string.agent_fast).takeIf { agent.fast && pick.fast },
            stringResource(R.string.chat).takeIf { chat },
            permissions.label().takeIf {
                agent.permissions.size > 1 &&
                    (permissions != agent.defaultPermissions || permissions == AgentPermissions.UNRESTRICTED)
            },
            output.label().takeIf { outputs.isNotEmpty() && output != agent.defaultOutput }
        ).joinToString(" \u00b7 ")
        val turn by animateFloatAsState(if (more) 180f else 0f, snappy(), label = "more")
        ListButton(onClick = { more = !more }, enabled = enabled) {
            ListLine(
                stringResource(R.string.more),
                Modifier.semantics { stateDescription = chosen },
                leading = {
                    IconTile(
                        AppSymbol.MENU,
                        if (permissions == AgentPermissions.UNRESTRICTED) TileTint.amber else TileTint.graphite
                    )
                }
            ) {
                Text(
                    chosen,
                    style = KodosiType.body,
                    color = KodosiTheme.colors.inkMuted,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis
                )
                AppIcon(
                    AppSymbol.CHEVRON_DOWN,
                    Modifier.size(10.dp).graphicsLayer { rotationZ = turn },
                    tint = KodosiTheme.colors.inkFaint
                )
            }
        }
    }
    val shows = rare <= 1 || more
    if (shows && efforts.isNotEmpty()) {
        MenuPicker(
            stringResource(R.string.effort),
            pick.effort?.let { effortLabel(it) } ?: stringResource(R.string.default_value),
            listOf("" to stringResource(R.string.default_value)) + efforts.map { it to effortLabel(it) },
            leading = { IconTile(AppSymbol.GAUGE, TileTint.amber) },
            enabled = enabled
        ) {
            scope.launch { model.runAction { launcher.choose(pick.copy(effort = it.ifBlank { null })) } }
        }
    }
    if (shows && state.contexts.isNotEmpty()) {
        val ownWindow = stringResource(R.string.context_window_own)
        val costsMore = stringResource(R.string.context_window_costs_more)
        MenuPicker(
            stringResource(R.string.context_window),
            context?.label ?: ownWindow,
            listOf("" to stringResource(R.string.automatic)) + state.contexts.map { it.id to it.label },
            leading = { IconTile(AppSymbol.CHIP, TileTint.purple) },
            enabled = enabled,
            subtitle = costsMore.takeIf { context?.costsMore == true },
            details = mapOf("" to ownWindow) + state.contexts.filter { it.costsMore }.associate { it.id to costsMore }
        ) {
            scope.launch { model.runAction { launcher.choose(pick.copy(context = it.ifBlank { null })) } }
        }
    }
    if (shows && agent.fast) {
        SwitchRow(
            stringResource(R.string.agent_fast),
            pick.fast,
            { on -> scope.launch { model.runAction { launcher.choose(pick.copy(fast = on)) } } },
            leading = { IconTile(AppSymbol.BOLT, AgentKind.of(agent.agent).tint()) },
            subtitle = stringResource(R.string.agent_fast_detail),
            enabled = enabled
        )
    }
    if (shows && agent.chat) {
        MenuPicker(
            stringResource(R.string.opens_in),
            stringResource(if (chat) R.string.chat else R.string.terminal),
            listOf("terminal" to stringResource(R.string.terminal), "chat" to stringResource(R.string.chat)),
            leading = { IconTile(if (chat) AppSymbol.CHAT else AppSymbol.TERMINAL, AgentKind.of(agent.agent).tint()) },
            enabled = enabled,
            details = mapOf(
                "terminal" to stringResource(openingDetail(agent.ownChat, chat = false)),
                "chat" to stringResource(openingDetail(agent.ownChat, chat = true))
            )
        ) {
            scope.launch { model.runAction { launcher.choose(pick.copy(chat = it == "chat")) } }
        }
    }
    if (shows && agent.permissions.size > 1) {
        MenuPicker(
            stringResource(R.string.agent_permissions),
            permissions.label(),
            agent.permissions.map { it.name to it.label() },
            leading = { IconTile(permissions.symbol, TileTint.orange) },
            enabled = enabled,
            details = agent.permissions.associate { it.name to it.detail(AgentKind.of(agent.agent)) }
        ) {
            scope.launch { model.runAction { launcher.choose(pick.copy(permissions = AgentPermissions.valueOf(it))) } }
        }
    }
    if (shows && outputs.isNotEmpty()) {
        MenuPicker(
            stringResource(R.string.agent_output),
            output.label(),
            outputs.map { it.name to it.label() },
            leading = { IconTile(AppSymbol.LIST, TileTint.blue) },
            enabled = enabled,
            details = outputs.associate { it.name to it.detail() }
        ) {
            scope.launch { model.runAction { launcher.choose(pick.copy(output = AgentOutput.valueOf(it))) } }
        }
    }
    if (state.loadingUsage && agent.reportsUsage && agent.accounts.any { it.identity != null }) {
        ProgressCaption(stringResource(R.string.reading_usage), Modifier.padding(horizontal = 16.dp, vertical = 8.dp))
    }
    state.usage.filter { it.string("agent") == agent.agent }.forEach { usage ->
        usage.objects("limits").forEach { limit -> UsageReading(usage, limit) }
    }
}

@Composable
private fun UsageReading(usage: JsonObject, limit: JsonObject) {
    val colors = KodosiTheme.colors
    val used = (limit.number("used") ?: 0).coerceIn(0, 100)
    val tint = when (limit.string("level")) {
        "reached" -> colors.danger
        "near" -> colors.caution
        else -> colors.inkMuted
    }
    val locale = LocalConfiguration.current.locales[0]
    val percent = remember(used, locale) { NumberFormat.getPercentInstance(locale).format(used / 100.0) }
    val window = usageWindow(limit.number("hours")?.toInt(), limit.string("scope"))
    ListLine(usage.string("account").orEmpty(), subtitle = window, leading = {
        Canvas(Modifier.size(26.dp)) {
            val stroke = Stroke(2.dp.toPx(), cap = StrokeCap.Round)
            drawArc(colors.ink.copy(alpha = 0.12f), -90f, 360f, false, style = stroke)
            if (used > 0) drawArc(tint, -90f, used * 3.6f, false, style = stroke)
        }
    }) { Text(percent, style = KodosiType.mono, color = tint) }
}

@Composable
internal fun usageWindow(hours: Int?, scope: String?): String {
    val days = hours?.takeIf { it > DAY_HOURS && it % DAY_HOURS == 0 }?.div(DAY_HOURS)
    return if (scope == null) {
        when {
            hours == null -> stringResource(R.string.usage_month)
            hours == WEEK_HOURS -> stringResource(R.string.usage_week)
            days != null -> pluralStringResource(R.plurals.usage_days, days, days)
            else -> pluralStringResource(R.plurals.usage_hours, hours, hours)
        }
    } else {
        when {
            hours == null -> stringResource(R.string.usage_scope_month, scope)
            hours == WEEK_HOURS -> stringResource(R.string.usage_scope_week, scope)
            days != null -> pluralStringResource(R.plurals.usage_scope_days, days, scope, days)
            else -> pluralStringResource(R.plurals.usage_scope_hours, hours, scope, hours)
        }
    }
}

@Composable
internal fun shortUsageWindow(hours: Int?, scope: String?): String = when {
    scope != null -> scope
    hours == null -> stringResource(R.string.usage_window_month)
    hours == DAY_HOURS -> stringResource(R.string.usage_window_day)
    hours == WEEK_HOURS -> stringResource(R.string.usage_window_week)
    hours % DAY_HOURS == 0 -> stringResource(R.string.usage_window_days, hours / DAY_HOURS)
    else -> stringResource(R.string.usage_window_hours, hours)
}

private const val WAKE = "wake:"
private const val DAY_HOURS = 24
private const val WEEK_HOURS = 7 * DAY_HOURS

@Composable
private fun FolderChoices(
    launcher: Launcher,
    model: AppModel,
    initial: String?,
    modifier: Modifier,
    choose: (String) -> Unit
) {
    val state by launcher.state.collectAsStateWithLifecycle()
    val folders = state.folders
    val scope = rememberCoroutineScope()
    var loading by remember { mutableStateOf(true) }
    LaunchedEffect(launcher) {
        try {
            model.runAction { launcher.folders(initial) }
        } finally {
            loading = false
        }
    }
    val load: (String) -> Unit = { path ->
        loading = true
        scope.launch {
            try {
                model.runAction { launcher.folders(path) }
            } finally {
                loading = false
            }
        }
    }
    Column(modifier.fillMaxWidth()) {
        LazyColumn(Modifier.weight(1f).padding(horizontal = 20.dp)) {
            item {
                Text(
                    folders?.let { it.shown(it.path) }.orEmpty(),
                    style = KodosiType.mono,
                    color = KodosiTheme.colors.inkMuted,
                    modifier = Modifier.padding(vertical = 12.dp),
                    overflow = TextOverflow.MiddleEllipsis,
                    maxLines = 2
                )
            }
            if (loading) {
                item { ProgressCaption(stringResource(R.string.loading)) }
            } else {
                if (!folders?.recent.isNullOrEmpty()) {
                    item {
                        MenuPicker(
                            stringResource(R.string.recent_folders),
                            stringResource(R.string.browse_folders),
                            folders.recent.map { it to folders.shown(it) },
                            leading = { AppIcon(AppSymbol.FOLDER) },
                            choose = load
                        )
                    }
                }
                folders?.parent?.let { parent ->
                    item {
                        ListButton(onClick = { load(parent) }) {
                            ListLine(stringResource(R.string.parent_folder), leading = { AppIcon(AppSymbol.ARROW_UP) })
                        }
                    }
                }
                items(folders?.folders.orEmpty(), key = { it }) { child ->
                    ListButton(onClick = { folders?.let { load(it.child(child)) } }) {
                        ListLine(child, leading = { AppIcon(AppSymbol.FOLDER, tint = TileTint.teal) }) {
                            AppIcon(AppSymbol.FORWARD, Modifier.size(10.dp))
                        }
                    }
                }
            }
        }
        KodosiButton(
            stringResource(R.string.use_folder),
            { folders?.let { choose(it.path) } },
            enabled = !loading && folders != null,
            size = ButtonSize.LARGE,
            modifier = Modifier.fillMaxWidth().padding(horizontal = 20.dp, vertical = 12.dp)
        )
    }
}

@StringRes
private fun openingDetail(ownChat: Boolean, chat: Boolean): Int = when {
    ownChat && chat -> R.string.opens_in_own_chat_detail
    ownChat -> R.string.opens_in_own_terminal_detail
    chat -> R.string.opens_in_chat_detail
    else -> R.string.opens_in_terminal_detail
}
