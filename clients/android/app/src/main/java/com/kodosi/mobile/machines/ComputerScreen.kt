package com.kodosi.mobile.machines

import android.Manifest
import android.os.Build
import androidx.annotation.StringRes
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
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
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.sessions.AgentKind
import com.kodosi.mobile.sessions.StatusForm
import com.kodosi.mobile.sessions.agentLabel
import com.kodosi.mobile.ui.AgentMark
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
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
import com.kodosi.mobile.ui.PageHeader
import com.kodosi.mobile.ui.StatusSign
import com.kodosi.mobile.ui.TileTint
import com.kodosi.mobile.ui.rememberRuntimePermission
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch

private class AwakeChoice(val value: String, @StringRes val title: Int, val symbol: AppSymbol, val tint: Color)

private val awakeChoices = listOf(
    AwakeChoice("agents", R.string.keep_awake_agents, AppSymbol.AGENTS, TileTint.blue),
    AwakeChoice("always", R.string.keep_awake_always, AppSymbol.AWAKE, TileTint.orange),
    AwakeChoice("never", R.string.keep_awake_never, AppSymbol.ASLEEP, TileTint.purple)
)

@Composable
fun ComputerScreen(model: AppModel, id: String, back: (() -> Unit)?) {
    val account by model.account.state.collectAsStateWithLifecycle()
    val colors = KodosiTheme.colors
    val scope = rememberCoroutineScope()
    val device = account.devices.firstOrNull { it.deviceId == id }
    val power = account.power[id]
    val online = account.computers.any { it.deviceId == id }
    var sleeping by remember { mutableStateOf(false) }
    var testing by remember { mutableStateOf(false) }
    var removing by remember { mutableStateOf(false) }
    var askingNetwork by remember { mutableStateOf(false) }
    var declinedNetwork by remember { mutableStateOf(false) }
    var pendingWake by remember { mutableStateOf<(() -> Unit)?>(null) }
    var retryAfterGrant by remember { mutableStateOf(false) }
    val localNetwork = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.CINNAMON_BUN) {
        rememberRuntimePermission(Manifest.permission.ACCESS_LOCAL_NETWORK, model.preferences) { granted ->
            val pending = pendingWake
            pendingWake = null
            if (pending != null) {
                pending()
            } else if (granted && retryAfterGrant) {
                retryAfterGrant = false
                if (power?.canWake == true) model.account.wakeComputer(id)
            } else {
                retryAfterGrant = false
            }
        }
    } else {
        null
    }
    fun runWithLocalNetwork(action: () -> Unit) {
        if (localNetwork != null &&
            !localNetwork.granted &&
            !localNetwork.permanentlyDenied &&
            !model.preferences.localNetworkAsked &&
            !declinedNetwork
        ) {
            pendingWake = action
            askingNetwork = true
        } else {
            action()
        }
    }
    val launcher = model.launcher(id)
    val launched by launcher.state.collectAsStateWithLifecycle()
    val agents = if (online) launched.agents else emptyList()
    SideEffect(device == null) {
        if (device == null) back?.invoke()
    }
    LaunchedEffect(launcher, online) {
        if (!online) return@LaunchedEffect
        try {
            launcher.agents()
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (_: Exception) {
        }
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
                            runWithLocalNetwork { model.account.wakeComputer(id) }
                        })
                    } else if (online) {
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
                                if (canAsk) {
                                    model.preferences.localNetworkAsked()
                                    retryAfterGrant = true
                                    localNetwork.request(openSettingsOnSilentReject = true)
                                } else {
                                    localNetwork.openSettings()
                                }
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
                                enabled = online && power.busy == null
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
                            if (power.canTest) {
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
            if (agents.isNotEmpty()) {
                item {
                    ListGroup {
                        ListLine(
                            stringResource(R.string.computer_agents),
                            leading = { IconTile(AppSymbol.AGENTS, TileTint.blue) }
                        ) {
                            agents.forEach { agent ->
                                val kind = AgentKind.of(agent.agent)
                                val label = agentLabel(kind)
                                AgentMark(kind, 26.dp, Modifier.semantics { contentDescription = label })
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
    if (sleeping) {
        ConfirmDialog(
            stringResource(R.string.sleep_computer_title, device.label),
            listOfNotNull(stringResource(R.string.sleep_computer_message), power?.sleepWarning).joinToString("\n\n"),
            stringResource(R.string.sleep_computer),
            { sleeping = false },
            {
                sleeping = false
                scope.launch { model.runAction { model.account.sleepComputer(device) } }
            }
        )
    }
    if (testing) {
        ConfirmDialog(
            stringResource(R.string.check_wake_title, device.label),
            stringResource(R.string.check_wake_message),
            stringResource(R.string.check_wake),
            { testing = false },
            {
                testing = false
                runWithLocalNetwork { model.account.testWake(device) }
            }
        )
    }
    if (askingNetwork) {
        ConfirmDialog(
            stringResource(R.string.local_network_title),
            stringResource(R.string.local_network_reason),
            stringResource(R.string.local_network_continue),
            {
                askingNetwork = false
                declinedNetwork = true
                val pending = pendingWake
                pendingWake = null
                pending?.invoke()
            },
            {
                askingNetwork = false
                if (localNetwork != null) {
                    model.preferences.localNetworkAsked()
                    localNetwork.request()
                } else {
                    val pending = pendingWake
                    pendingWake = null
                    pending?.invoke()
                }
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
