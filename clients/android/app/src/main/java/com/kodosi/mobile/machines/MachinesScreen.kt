package com.kodosi.mobile.machines

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.account.ComputerPower
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.ButtonKind
import com.kodosi.mobile.ui.ButtonSize
import com.kodosi.mobile.ui.EmptyState
import com.kodosi.mobile.ui.IconTile
import com.kodosi.mobile.ui.KodosiButton
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.ListButton
import com.kodosi.mobile.ui.ListGroup
import com.kodosi.mobile.ui.ListLine
import com.kodosi.mobile.ui.PageHeader
import com.kodosi.mobile.ui.TileTint
import com.kodosi.mobile.ui.rememberLocalNetworkGate

@Composable
fun MachinesScreen(model: AppModel, back: (() -> Unit)?, terminal: (String) -> Unit, open: (String) -> Unit) {
    val account by model.account.state.collectAsStateWithLifecycle()
    val colors = KodosiTheme.colors
    val machines = account.machines
    val wakeGate = rememberLocalNetworkGate(
        model.preferences,
        R.string.local_network_wake_title,
        R.string.local_network_wake_reason,
        rememberDecline = false
    )
    machines.singleOrNull()?.let {
        ComputerScreen(model, it.deviceId, back, terminal)
        return
    }
    Column(Modifier.fillMaxSize(), horizontalAlignment = Alignment.CenterHorizontally) {
        PageHeader(stringResource(R.string.machines), back)
        if (machines.isEmpty()) {
            EmptyState(
                stringResource(R.string.no_computer),
                stringResource(R.string.no_computer_message),
                AppSymbol.COMPUTER
            )
            return@Column
        }
        LazyColumn(
            Modifier.weight(1f).widthIn(max = 760.dp).fillMaxWidth(),
            contentPadding = PaddingValues(start = 16.dp, end = 16.dp, bottom = 24.dp)
        ) {
            item {
                ListGroup {
                    machines.forEach { machine ->
                        val power = account.power[machine.deviceId]
                        val online = machine.deviceId in account.onlineHosts
                        ListButton({ open(machine.deviceId) }) {
                            ListLine(
                                machine.label,
                                subtitle = computerKind(power, online).ifEmpty { null },
                                leading = { IconTile(computerSymbol(power?.system), TileTint.graphite) }
                            ) {
                                if (power?.busy != null) {
                                    Text(
                                        stringResource(if (power.waking) R.string.waking else R.string.checking_wake),
                                        style = KodosiType.footnote,
                                        color = colors.inkMuted
                                    )
                                } else if (power?.canWake == true) {
                                    val wake = stringResource(R.string.wake_named, machine.label)
                                    KodosiButton(
                                        stringResource(R.string.wake_computer),
                                        { wakeGate.run { model.account.wakeComputer(machine.deviceId) } },
                                        Modifier.semantics { contentDescription = wake },
                                        kind = ButtonKind.SECONDARY,
                                        size = ButtonSize.SMALL
                                    )
                                }
                                AppIcon(AppSymbol.FORWARD, Modifier.size(10.dp), tint = colors.inkFaint)
                            }
                        }
                    }
                }
            }
        }
    }
}

fun computerSymbol(system: String?): AppSymbol = when (system) {
    "mac" -> AppSymbol.COMPUTER_MAC
    "windows" -> AppSymbol.COMPUTER_WINDOWS
    "linux" -> AppSymbol.COMPUTER_LINUX
    else -> AppSymbol.COMPUTER
}

@Composable
fun computerKind(power: ComputerPower?, online: Boolean): String {
    if (power == null) return if (online) "" else stringResource(R.string.offline)
    return listOfNotNull(
        when (power.system) {
            "mac" -> "Mac"
            "windows" -> "Windows"
            "linux" -> "Linux"
            else -> null
        },
        when (power.away) {
            "asleep" -> stringResource(R.string.computer_asleep)
            "offline" -> stringResource(R.string.offline)
            else -> null
        }
    ).joinToString(" · ")
}
