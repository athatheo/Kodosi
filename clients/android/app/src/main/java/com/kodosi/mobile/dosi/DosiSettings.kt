package com.kodosi.mobile.dosi

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.launcher.AgentAccountPicker
import com.kodosi.mobile.launcher.AgentPick
import com.kodosi.mobile.launcher.AgentRows
import com.kodosi.mobile.launcher.picker
import com.kodosi.mobile.ui.ActionIcon
import com.kodosi.mobile.ui.AgentMark
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.ErrorNote
import com.kodosi.mobile.ui.IconTile
import com.kodosi.mobile.ui.KodosiSheet
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.ListGroup
import com.kodosi.mobile.ui.MenuPicker
import com.kodosi.mobile.ui.OfflineNote
import com.kodosi.mobile.ui.ProgressCaption
import com.kodosi.mobile.ui.SpacedRow
import com.kodosi.mobile.ui.TileTint
import com.kodosi.mobile.ui.WhileResumed
import com.kodosi.mobile.ui.agentLabel
import com.kodosi.mobile.ui.rememberWork

@Composable
internal fun DosiSettings(model: AppModel, dismiss: () -> Unit) {
    val account by model.account.state.collectAsStateWithLifecycle()
    val state = model.dosi.state.collectAsStateWithLifecycle()
    val selected by remember { derivedStateOf { model.dosiTalk.computer ?: state.value.status.computer } }
    val computers by remember(account) { derivedStateOf { state.value.computers(account) } }
    val computer = selected
    val reachable = account.isOnline(computer?.device)
    val picker = computers.size > 1 || (computers.isNotEmpty() && computer == null)
    KodosiSheet(dismiss) { close ->
        Column(
            Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = 20.dp)
                .padding(bottom = 24.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp)
        ) {
            SpacedRow(10.dp) {
                Text(
                    stringResource(R.string.dosi_settings),
                    modifier = Modifier.weight(1f).semantics { heading() },
                    style = KodosiType.headline,
                    color = KodosiTheme.colors.ink
                )
                ActionIcon(AppSymbol.CLOSE, R.string.close, close)
            }
            if (picker) {
                DosiComputers(
                    computers,
                    computer,
                    reachable,
                    enabled = model.dosiTalk.phase == DosiTalk.Phase.OFF && !model.dosi.draft.sending,
                    model.dosi::pick
                )
            }
            when {
                !account.online -> OfflineNote(model.account::retryConnection)

                computers.isEmpty() -> Text(stringResource(R.string.dosi_enable_computer))

                computer != null && reachable -> key(account.userId, computer.device) {
                    DosiAgentSettings(model, computer, showName = !picker)
                }

                computer != null && !picker -> Text(stringResource(R.string.computer_offline, computer.name))
            }
        }
    }
}

@Composable
private fun DosiAgentSettings(model: AppModel, computer: DosiComputer, showName: Boolean) {
    val launcher = model.launcher(computer.device)
    WhileResumed(launcher) { launcher.look(dosi = true) }
    val state by launcher.state.collectAsStateWithLifecycle()
    val setup = state.dosi
    if (setup == null) {
        state.failure?.let { ErrorNote(it) } ?: ProgressCaption(stringResource(R.string.loading))
        return
    }
    val agents = state.allAgents.filter { it.installed && it.dosi }
    val agent = agents.firstOrNull { it.agent == setup.agent } ?: agents.firstOrNull()
    if (agent == null) {
        Text(stringResource(R.string.no_dosi_agents))
        return
    }
    val pick = setup.pick(agent.agent)
    val models = agent.picker(model, launcher)
    val work = rememberWork()
    val enabled = !work.busy
    fun choose(next: AgentPick) {
        if (next != pick) work.start { launcher.chooseForDosi(next) }
    }
    ListGroup(title = computer.name.takeIf { showName }, footer = stringResource(R.string.dosi_next_message)) {
        MenuPicker(
            stringResource(R.string.agent),
            agentLabel(agent.kind),
            agents.map { it.agent to agentLabel(it.kind) },
            leading = { AgentMark(agent.kind, 28.dp) },
            enabled = enabled
        ) { if (it != agent.agent) work.start { launcher.chooseForDosi(it) } }
        key(agent.agent, pick.account) {
            AgentAccountPicker(pick, agent, enabled, ::choose) { IconTile(AppSymbol.PERSON, TileTint.blue) }
            val rows = AgentRows(agent.kind, models.catalog, pick.settings, waiting = null, enabled) {
                choose(pick.with(it))
            }
            rows.Model(models.onOpen)
            rows.Effort()
        }
    }
    work.failure?.let { ErrorNote(it) }
    if (models.loading || work.busy) ProgressCaption(stringResource(R.string.loading))
}
