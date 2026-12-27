package com.kodosi.mobile.launcher

import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.chat.dock.UsageRing
import com.kodosi.mobile.chat.dock.tint
import com.kodosi.mobile.ui.AgentMark
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.IconTile
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.ListLine
import com.kodosi.mobile.ui.MenuPicker
import com.kodosi.mobile.ui.ProgressCaption
import com.kodosi.mobile.ui.TileTint
import com.kodosi.mobile.ui.percentWords
import com.kodosi.mobile.ui.tint

@Composable
internal fun AgentAccountPicker(
    pick: AgentPick,
    agent: AgentInfo,
    enabled: Boolean,
    choose: (AgentPick) -> Unit,
    leading: @Composable (Int) -> Unit = { AgentMark(agent.kind, 28.dp, account = it) }
) {
    if (agent.accounts.size > 1 || (agent.addsAccounts && agent.accounts.isNotEmpty())) {
        val account = agent.accounts.indexOfFirst { it.name == pick.account }.coerceAtLeast(0)
        MenuPicker(
            stringResource(R.string.account),
            agent.accounts[account].title,
            agent.accounts.map { it.name to it.title },
            leading = { leading(account) },
            enabled = enabled,
            subtitle = agent.accounts[account].identity ?: stringResource(R.string.account_signs_in_later)
        ) { choose(pick.copy(account = it)) }
    }
}

/** What the chosen agent starts with, as rows. */
@Composable
internal fun AgentOptions(
    model: AppModel,
    launcher: Launcher,
    pick: AgentPick,
    agent: AgentInfo,
    enabled: Boolean,
    chatOnly: Boolean
) {
    val permissions = pick.permissions ?: agent.defaultPermissions
    fun choose(next: AgentPick) = model.act { launcher.choose(next) }
    AgentAccountPicker(pick, agent, enabled, ::choose)
    val settings = pick.settings.copy(permissions = permissions)
    val rows = AgentRows(agent.kind, agent.models, settings, waiting = null, enabled) { choose(pick.with(it)) }
    rows.Model(agent.picker(model, launcher).onOpen)
    rows.Effort()
    rows.ContextWindow()
    if (agent.fast) rows.Fast()
    val chat = agent.chat && (chatOnly || pick.chat)
    if (agent.chat) {
        MenuPicker(
            stringResource(R.string.opens_in),
            stringResource(if (chat) R.string.chat else R.string.terminal),
            listOf("terminal" to stringResource(R.string.terminal), "chat" to stringResource(R.string.chat)),
            leading = { IconTile(if (chat) AppSymbol.CHAT else AppSymbol.TERMINAL, agent.kind.tint()) },
            enabled = enabled && !chatOnly,
            details = mapOf(
                "terminal" to openingDetail(agent.ownChat, chat = false),
                "chat" to openingDetail(agent.ownChat, chat = true)
            )
        ) { choose(pick.copy(chat = it == "chat")) }
    }
    if (agent.permissions.size > 1) rows.Permissions(agent.permissions)
    if (agent.outputs.isNotEmpty() && !(chat && agent.ownChat)) {
        val output = pick.output ?: agent.defaultOutput
        MenuPicker(
            stringResource(R.string.agent_output),
            output.label(),
            agent.outputs.map { it.name to it.label() },
            leading = { IconTile(AppSymbol.LIST, TileTint.blue) },
            enabled = enabled,
            details = agent.outputs.associate { it.name to it.detail() }
        ) { choose(pick.copy(output = AgentOutput.valueOf(it))) }
    }
    if (agent.accounts.any { it.usagePending }) {
        ProgressCaption(stringResource(R.string.reading_usage), Modifier.padding(horizontal = 16.dp, vertical = 8.dp))
    }
    agent.accounts.forEach { account ->
        account.usage?.limits.orEmpty().forEach { limit ->
            ListLine(account.label, subtitle = limit.window, leading = {
                UsageRing(limit.used / 100f, limit.level, Modifier.size(26.dp), stroke = 2.dp)
            }) { Text(percentWords(limit.used), style = KodosiType.mono, color = limit.level.tint()) }
        }
    }
}
