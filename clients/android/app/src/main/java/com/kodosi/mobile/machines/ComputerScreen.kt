package com.kodosi.mobile.machines

import androidx.annotation.StringRes
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.sessions.AgentKind
import com.kodosi.mobile.sessions.StatusForm
import com.kodosi.mobile.sessions.agentLabel
import com.kodosi.mobile.ui.AgentMark
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.BreathingDot
import com.kodosi.mobile.ui.ButtonKind
import com.kodosi.mobile.ui.ButtonSize
import com.kodosi.mobile.ui.ConfirmDialog
import com.kodosi.mobile.ui.ErrorNote
import com.kodosi.mobile.ui.IconTile
import com.kodosi.mobile.ui.KodosiButton
import com.kodosi.mobile.ui.KodosiTextButton
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.ListButton
import com.kodosi.mobile.ui.ListGroup
import com.kodosi.mobile.ui.ListLine
import com.kodosi.mobile.ui.MarkActivity
import com.kodosi.mobile.ui.PageHeader
import com.kodosi.mobile.ui.StatusSign
import com.kodosi.mobile.ui.TileTint
import com.kodosi.mobile.ui.rememberLocalNetworkGate
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch

private class AwakeChoice(val value: String, @StringRes val title: Int, val symbol: AppSymbol, val tint: Color)

private val awakeChoices = listOf(
    AwakeChoice("agents", R.string.keep_awake_agents, AppSymbol.AGENTS, TileTint.blue),
    AwakeChoice("always", R.string.keep_awake_always, AppSymbol.AWAKE, TileTint.orange),
    AwakeChoice("never", R.string.keep_awake_never, AppSymbol.ASLEEP, TileTint.purple)
)

@Composable
fun ComputerScreen(model: AppModel, id: String, back: (() -> Unit)?, terminal: (String) -> Unit) {
    key(id) { ComputerDetail(model, id, back, terminal) }
}

@Composable
private fun ComputerDetail(model: AppModel, id: String, back: (() -> Unit)?, terminal: (String) -> Unit) {
    val account by model.account.state.collectAsStateWithLifecycle()
    val colors = KodosiTheme.colors
    val scope = rememberCoroutineScope()
    val device = account.otherDevice(id)
    val power = account.power[id]
    val online = account.online && device != null && id in account.onlineHosts
    val ready = account.readyForSleep(id)
    var sleeping by remember(ready) { mutableStateOf(false) }
    var testing by remember(ready) { mutableStateOf(false) }
    var removing by remember { mutableStateOf(false) }
    var retryAfterGrant by remember { mutableStateOf(false) }
    val localNetworkGate = rememberLocalNetworkGate(
        model.preferences,
        R.string.local_network_wake_title,
        R.string.local_network_wake_reason,
        rememberDecline = false
    ) { granted ->
        if (granted && retryAfterGrant) {
            retryAfterGrant = false
            if (power?.canWake == true) model.account.wakeComputer(id)
        } else {
            retryAfterGrant = false
        }
    }
    val localNetwork = localNetworkGate.permission
    val launcher = model.launcher(id)
    val launched by launcher.state.collectAsStateWithLifecycle()
    val orderedAgents = if (online) {
        val active = launched.allAgents.filter { it.installed || launched.tasks[it.agent]?.status == "running" }
        val missing = launched.allAgents.filter { !it.installed && launched.tasks[it.agent]?.status != "running" }
        active + missing
    } else {
        emptyList()
    }
    val failedTasks = orderedAgents.mapNotNull { info ->
        launched.tasks[info.agent]?.takeIf { it.status == "failed" && !it.message.isNullOrBlank() }
    }
    SideEffect(device == null) {
        if (device == null) back?.invoke()
    }
    LaunchedEffect(launcher, online) {
        if (!online) return@LaunchedEffect
        launch {
            try {
                launcher.agents()
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (_: Exception) {
            }
        }
        launch { launcher.checkUpdates() }
    }
    LifecycleResumeEffect(launcher, online) {
        val watching = if (online) scope.launch { launcher.watchTasks() } else null
        onPauseOrDispose { watching?.cancel() }
    }
    Column(Modifier.fillMaxSize(), horizontalAlignment = Alignment.CenterHorizontally) {
        PageHeader(device?.label.orEmpty(), back)
        if (device == null) return@Column
        LazyColumn(
            Modifier.weight(1f).widthIn(max = 760.dp).fillMaxWidth(),
            contentPadding = PaddingValues(start = 16.dp, end = 16.dp, top = 8.dp, bottom = 24.dp),
            verticalArrangement = Arrangement.spacedBy(22.dp)
        ) {
            item {
                Column(
                    Modifier.fillMaxWidth(),
                    horizontalAlignment = Alignment.CenterHorizontally,
                    verticalArrangement = Arrangement.spacedBy(8.dp)
                ) {
                    IconTile(computerSymbol(power?.system), TileTint.graphite, 56.dp)
                    Text(device.label, style = KodosiType.title, color = colors.ink, textAlign = TextAlign.Center)
                    val kind = computerKind(power, online)
                    if (kind.isNotEmpty()) {
                        Text(kind, style = KodosiType.footnote, color = colors.inkMuted, textAlign = TextAlign.Center)
                    }
                    if (power?.busy != null) {
                        Text(
                            stringResource(if (power.waking) R.string.waking else R.string.checking_wake),
                            style = KodosiType.footnote,
                            color = colors.inkMuted
                        )
                    } else if (power?.canWake == true) {
                        KodosiButton(stringResource(R.string.wake_computer), {
                            localNetworkGate.run { model.account.wakeComputer(id) }
                        })
                    } else if (ready != null) {
                        KodosiButton(stringResource(R.string.sleep_computer), {
                            sleeping = true
                        }, kind = ButtonKind.SECONDARY)
                    }
                }
            }
            power?.problem?.let { problem ->
                item {
                    val action: (@Composable () -> Unit)? = if (
                        power.localNetworkRefused &&
                        localNetwork != null &&
                        !localNetwork.granted
                    ) {
                        {
                            val canAsk = !localNetwork.permanentlyDenied
                            KodosiTextButton(onClick = {
                                model.preferences.localNetworkAsked()
                                retryAfterGrant = true
                                localNetwork.request(openSettingsOnSilentReject = true)
                            }) {
                                Text(stringResource(if (canAsk) R.string.permission_allow else R.string.open_settings))
                            }
                        }
                    } else {
                        null
                    }
                    ErrorNote(problem, Modifier.fillMaxWidth(), action)
                }
            }
            if (power != null) {
                item {
                    ListGroup(
                        title = stringResource(R.string.stay_awake),
                        footer = stringResource(R.string.stay_awake_battery).takeIf { power.keepAwake == "always" }
                    ) {
                        awakeChoices.forEach { choice ->
                            val chosen = power.keepAwake == choice.value
                            ListButton(
                                {
                                    if (!chosen) model.account.keepAwake(id, choice.value)
                                },
                                Modifier.semantics { selected = chosen },
                                enabled = ready != null
                            ) {
                                ListLine(
                                    stringResource(choice.title),
                                    leading = { IconTile(choice.symbol, choice.tint) }
                                ) {
                                    if (chosen) {
                                        AppIcon(AppSymbol.CHECK, Modifier.size(14.dp), tint = colors.accentStrong)
                                    }
                                }
                            }
                        }
                    }
                }
            }
            power?.wakes?.let { wakes ->
                item {
                    ListGroup {
                        ListLine(
                            stringResource(R.string.wake_from_sleep),
                            subtitle = power.note.takeIf { wakes == "blocked" },
                            leading = { IconTile(AppSymbol.ALARM, TileTint.teal) }
                        ) {
                            when (wakes) {
                                "tested" -> StatusSign(StatusForm.DONE, 14.dp)
                                "blocked" -> StatusSign(StatusForm.FAILED, 14.dp)
                            }
                            if (ready?.canTest == true) {
                                KodosiButton(
                                    stringResource(R.string.check_wake),
                                    { testing = true },
                                    kind = ButtonKind.SECONDARY,
                                    size = ButtonSize.SMALL
                                )
                            }
                        }
                    }
                }
            }
            if (orderedAgents.isNotEmpty()) {
                item {
                    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        Row(
                            Modifier.fillMaxWidth().padding(start = 4.dp),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(8.dp)
                        ) {
                            Text(
                                stringResource(R.string.computer_agents),
                                style = KodosiType.subhead,
                                color = colors.inkMuted,
                                modifier = Modifier.weight(1f)
                            )
                            if (launched.checkingUpdates) {
                                Row(
                                    verticalAlignment = Alignment.CenterVertically,
                                    horizontalArrangement = Arrangement.spacedBy(6.dp)
                                ) {
                                    BreathingDot(colors.glowOrange)
                                    Text(
                                        stringResource(R.string.checking_wake),
                                        style = KodosiType.footnote,
                                        color = colors.inkMuted
                                    )
                                }
                            } else {
                                KodosiTextButton(onClick = { scope.launch { launcher.checkUpdates(force = true) } }) {
                                    Text(stringResource(R.string.check_for_updates))
                                }
                            }
                            if (launched.updatableAgents.size > 1) {
                                KodosiButton(
                                    stringResource(R.string.update_all),
                                    { scope.launch { launcher.updateAllAgents() } },
                                    kind = ButtonKind.PRIMARY,
                                    size = ButtonSize.SMALL
                                )
                            }
                        }
                        ListGroup {
                            orderedAgents.forEach { agent ->
                                val kind = AgentKind.of(agent.agent)
                                val label = agentLabel(kind)
                                val update = launched.updates[agent.agent]
                                val task = launched.tasks[agent.agent]
                                val running = task?.status == "running"
                                val hasUpdate = agent.installed && update?.updateAvailable == true && update.canUpdate
                                val upToDate =
                                    agent.installed && update?.updateAvailable == false && launched.updatesChecked &&
                                        !update.installedVersion.isNullOrBlank() &&
                                        !update.latestVersion.isNullOrBlank()
                                val subtitle = when {
                                    running && task.kind == "update" -> {
                                        val cur = update?.installedVersion
                                        val lat = update?.latestVersion
                                        if (!cur.isNullOrBlank() && !lat.isNullOrBlank() &&
                                            cur != lat
                                        ) {
                                            "$cur → $lat"
                                        } else {
                                            cur
                                        }
                                    }

                                    running -> null

                                    agent.installed -> {
                                        val cur = update?.installedVersion
                                        val lat = update?.latestVersion
                                        if (update?.updateAvailable == true && !cur.isNullOrBlank() &&
                                            !lat.isNullOrBlank()
                                        ) {
                                            "$cur → $lat"
                                        } else {
                                            cur
                                        }
                                    }

                                    else -> stringResource(R.string.not_installed)
                                }
                                val activity = when {
                                    running -> MarkActivity.WORKING
                                    agent.installed -> MarkActivity.AWAKE
                                    else -> MarkActivity.ASLEEP
                                }
                                ListLine(
                                    label,
                                    subtitle = subtitle,
                                    monoSubtitle = agent.installed && !subtitle.isNullOrBlank(),
                                    titleColor = if (agent.installed || running) colors.ink else colors.inkMuted,
                                    leading = { AgentMark(kind, 28.dp, activity = activity) }
                                ) {
                                    if (running) {
                                        Row(
                                            verticalAlignment = Alignment.CenterVertically,
                                            horizontalArrangement = Arrangement.spacedBy(6.dp)
                                        ) {
                                            BreathingDot(colors.glowOrange)
                                            Text(
                                                stringResource(
                                                    if (task.kind ==
                                                        "install"
                                                    ) {
                                                        R.string.installing
                                                    } else {
                                                        R.string.updating
                                                    }
                                                ),
                                                style = KodosiType.footnote,
                                                color = colors.inkMuted
                                            )
                                        }
                                    } else if (agent.installed) {
                                        if (hasUpdate ||
                                            (launched.updatesChecked && !upToDate && update?.canUpdate == true)
                                        ) {
                                            KodosiButton(
                                                stringResource(R.string.update),
                                                { scope.launch { launcher.updateAgent(agent.agent) } },
                                                kind = ButtonKind.SECONDARY,
                                                size = ButtonSize.SMALL
                                            )
                                        } else if (upToDate) {
                                            val upToDateLabel = stringResource(R.string.up_to_date)
                                            StatusSign(
                                                StatusForm.DONE,
                                                14.dp,
                                                Modifier.semantics { contentDescription = upToDateLabel }
                                            )
                                        }
                                    } else {
                                        KodosiButton(
                                            stringResource(R.string.install),
                                            { scope.launch { launcher.installAgent(agent.agent) } },
                                            kind = ButtonKind.SECONDARY,
                                            size = ButtonSize.SMALL
                                        )
                                    }
                                }
                            }
                        }
                        failedTasks.forEach { task ->
                            val message = task.message ?: return@forEach
                            val command = task.command
                            val next = if (command == null) R.string.try_again else R.string.run_in_session
                            ErrorNote(message, Modifier.fillMaxWidth()) {
                                KodosiButton(
                                    stringResource(next),
                                    {
                                        scope.launch {
                                            when {
                                                command != null -> model.runAction {
                                                    launcher.run(command)?.let(terminal)
                                                }

                                                task.kind == "install" -> launcher.installAgent(task.agent)

                                                else -> launcher.updateAgent(task.agent)
                                            }
                                        }
                                    },
                                    kind = ButtonKind.SECONDARY,
                                    size = ButtonSize.SMALL
                                )
                            }
                        }
                    }
                }
            }
            if (device.deviceId != account.selfDeviceId) {
                item {
                    KodosiTextButton(onClick = { removing = true }, Modifier.padding(start = 4.dp)) {
                        Text(stringResource(R.string.remove), color = colors.danger)
                    }
                }
            }
        }
    }
    if (device == null) return
    if (sleeping && ready != null) {
        ConfirmDialog(
            stringResource(R.string.sleep_computer_title, device.label),
            listOfNotNull(stringResource(R.string.sleep_computer_message), ready.sleepWarning).joinToString("\n\n"),
            stringResource(R.string.sleep_computer),
            { sleeping = false },
            {
                sleeping = false
                scope.launch { model.runAction { model.account.sleepComputer(ready) } }
            }
        )
    }
    if (testing && ready?.canTest == true) {
        ConfirmDialog(
            stringResource(R.string.check_wake_title, device.label),
            stringResource(R.string.check_wake_message),
            stringResource(R.string.check_wake),
            { testing = false },
            {
                testing = false
                localNetworkGate.run { model.account.testWake(ready) }
            }
        )
    }
    if (removing) {
        ConfirmDialog(
            stringResource(R.string.remove),
            stringResource(R.string.remove_device_message),
            stringResource(R.string.remove),
            { removing = false },
            {
                scope.launch {
                    model.runAction {
                        model.account.revokeDevice(device)
                        removing = false
                    }
                }
            },
            destructive = true
        )
    }
}
