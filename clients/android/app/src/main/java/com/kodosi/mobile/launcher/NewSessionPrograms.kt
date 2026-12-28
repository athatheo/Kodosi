package com.kodosi.mobile.launcher

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.projects.ProjectStore
import com.kodosi.mobile.sessions.AgentKind
import com.kodosi.mobile.sessions.TerminalLook
import com.kodosi.mobile.sessions.shownLook
import com.kodosi.mobile.ui.AgentMark
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.ButtonSize
import com.kodosi.mobile.ui.ChoicePill
import com.kodosi.mobile.ui.ErrorNote
import com.kodosi.mobile.ui.IconTile
import com.kodosi.mobile.ui.KodosiButton
import com.kodosi.mobile.ui.KodosiTextButton
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.ListButton
import com.kodosi.mobile.ui.ListGroup
import com.kodosi.mobile.ui.ListLine
import com.kodosi.mobile.ui.Loading
import com.kodosi.mobile.ui.MenuPicker
import com.kodosi.mobile.ui.ProgressCaption
import com.kodosi.mobile.ui.Radius
import com.kodosi.mobile.ui.RowArrow
import com.kodosi.mobile.ui.SpacedRow
import com.kodosi.mobile.ui.TileTint
import com.kodosi.mobile.ui.Work
import com.kodosi.mobile.ui.agentLabel
import com.kodosi.mobile.ui.compactIme
import com.kodosi.mobile.ui.terminalTile

/** The page of the sheet where a person picks the program, and what it starts with. */
@Composable
internal fun ProgramStep(
    model: AppModel,
    draft: NewSession,
    launcher: Launcher,
    work: Work,
    short: Boolean,
    projectFolder: Loading<Unit>,
    openFolders: () -> Unit,
    computer: @Composable () -> Unit,
    started: (String) -> Unit
) {
    val state by launcher.state.collectAsStateWithLifecycle()
    val agent = state.agent?.takeIf { it.chat || !draft.chatOnly }
    val failure = work.failure ?: state.failure
    Column(Modifier.fillMaxSize(), verticalArrangement = Arrangement.Bottom) {
        LazyColumn(
            (if (short) Modifier.height(0.dp) else Modifier.weight(1f)).fillMaxWidth().padding(horizontal = 20.dp),
            verticalArrangement = Arrangement.spacedBy(18.dp)
        ) {
            item { Programs(model, launcher, draft.chatOnly, !work.busy) }
            if (failure == null) {
                if (!state.loaded || agent?.modelsPending == true) {
                    item { ProgressCaption(stringResource(R.string.loading)) }
                } else if (draft.chatOnly && state.agents.none { it.chat }) {
                    item { ErrorNote(stringResource(R.string.no_chat_agents)) }
                }
            }
            item {
                ListGroup {
                    computer()
                    FolderRow(draft.folder(launcher.computer, state.folders), state.folders, !work.busy, openFolders)
                    ProjectRow(model.projects, draft.project, !work.busy) { draft.project = it }
                    if (agent != null) {
                        AgentOptions(model, launcher, state.choice.pick(agent.agent), agent, !work.busy, draft.chatOnly)
                    }
                }
            }
            if (!draft.ready(launcher.computer)) {
                projectFolder.failure?.let { message ->
                    item {
                        ErrorNote(message) {
                            KodosiTextButton(stringResource(R.string.try_again), onClick = projectFolder::again)
                        }
                    }
                }
            }
            if (failure != null) item { ErrorNote(failure) }
        }
        StartBar(model, draft, launcher, agent, work, short, started)
    }
}

/** The shell and the agents of the computer. */
@Composable
private fun Programs(model: AppModel, launcher: Launcher, chatOnly: Boolean, enabled: Boolean) {
    val state by launcher.state.collectAsStateWithLifecycle()
    FlowRow(
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp)
    ) {
        if (!chatOnly) {
            ProgramChoice(AgentKind.SHELL, state.agent == null, enabled = state.loaded && enabled) {
                model.act { launcher.chooseAgent(null) }
            }
        }
        state.agents.filter { it.chat || !chatOnly }.forEach { entry ->
            ProgramChoice(entry.kind, entry == state.agent, enabled) {
                model.act { launcher.chooseAgent(entry.agent) }
            }
        }
    }
}

@Composable
private fun ProgramChoice(kind: AgentKind, selected: Boolean, enabled: Boolean, choose: () -> Unit) {
    ChoicePill(agentLabel(kind), selected, enabled, choose, Modifier.alpha(if (enabled) 1f else 0.5f)) {
        AgentMark(kind, 22.dp)
    }
}

@Composable
private fun FolderRow(folder: String?, places: FolderList?, enabled: Boolean, open: () -> Unit) {
    val focus = LocalFocusManager.current
    ListButton(onClick = {
        focus.clearFocus()
        open()
    }, enabled = enabled) {
        ListLine(
            stringResource(R.string.folder),
            subtitle = folder?.let { places?.shown(it) ?: it } ?: "~",
            leading = { IconTile(AppSymbol.FOLDER, TileTint.teal) }
        ) { RowArrow() }
    }
}

@Composable
private fun ProjectRow(store: ProjectStore, selected: String?, enabled: Boolean, choose: (String?) -> Unit) {
    val state by store.state.collectAsStateWithLifecycle()
    if (state.projects.isEmpty() && selected == null) return
    val noProject = stringResource(R.string.no_project)
    val name = selected?.let { state.project(it)?.name ?: stringResource(R.string.project_unavailable) } ?: noProject
    val options = buildList {
        add("" to noProject)
        state.projects.forEach { add(it.id to it.name) }
        if (selected != null && none { it.first == selected }) add(selected to name)
    }
    MenuPicker(
        stringResource(R.string.project),
        name,
        options,
        leading = { IconTile(AppSymbol.PROJECTS, TileTint.blue) },
        enabled = enabled
    ) { choose(it.ifEmpty { null }) }
}

/** The first words for the agent, and the key that starts it. On a short screen the key stands beside the words. */
@Composable
private fun StartBar(
    model: AppModel,
    draft: NewSession,
    launcher: Launcher,
    agent: AgentInfo?,
    work: Work,
    short: Boolean,
    started: (String) -> Unit
) {
    val state by launcher.state.collectAsStateWithLifecycle()
    val focus = LocalFocusManager.current
    val prompted = agent != null && !draft.chatOnly
    val start: @Composable (Modifier) -> Unit = { modifier ->
        KodosiButton(
            when {
                work.busy -> stringResource(R.string.working)
                agent != null -> stringResource(R.string.start_agent, agentLabel(agent.kind))
                draft.chatOnly -> stringResource(R.string.new_session)
                else -> stringResource(R.string.open_terminal)
            },
            onClick = {
                focus.clearFocus()
                val folder = draft.folder(launcher.computer, state.folders)
                work.start {
                    val first = model.firstWords.now().takeIf { prompted }
                    val session = launcher.start(agent, folder, first?.text, draft.project, draft.chatOnly)
                    if (first != null) model.firstWords.sent(first)
                    if (session != null) started(session)
                }
            },
            enabled = !work.busy && state.loaded && draft.ready(launcher.computer) &&
                (agent != null || !draft.chatOnly),
            size = ButtonSize.LARGE,
            modifier = modifier
        )
    }
    Column(
        Modifier.fillMaxWidth().padding(horizontal = 20.dp, vertical = if (short) 4.dp else 12.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp)
    ) {
        if (prompted) {
            val sessions by model.sessions.state.collectAsStateWithLifecycle()
            val known = sessions.sessions.firstOrNull { it.hostDeviceId == launcher.computer }
            SpacedRow(12.dp) {
                val look = shownLook(known?.look ?: TerminalLook.DARK)
                FirstPrompt(model.firstWords.box, !work.busy, look, Modifier.weight(2f))
                if (short) start(Modifier.weight(1f))
            }
        }
        if (!prompted || !short) start(Modifier.fillMaxWidth())
    }
}

@Composable
private fun FirstPrompt(prompt: TextFieldState, enabled: Boolean, look: TerminalLook, modifier: Modifier) {
    val ground = KodosiTheme.colors
    val compact = compactIme()
    KodosiTheme(dark = look == TerminalLook.DARK) {
        val colors = KodosiTheme.colors
        val label = stringResource(R.string.first_prompt)
        Row(
            modifier.heightIn(min = 48.dp).terminalTile(ground, Radius.lg, look = colors)
                .padding(horizontal = 14.dp, vertical = if (compact) 6.dp else 14.dp),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            verticalAlignment = if (compact) Alignment.CenterVertically else Alignment.Top
        ) {
            Text("\u276f", style = KodosiType.mono, color = colors.accent)
            BasicTextField(
                prompt,
                enabled = enabled,
                lineLimits = TextFieldLineLimits.MultiLine(maxHeightInLines = if (compact) 2 else 6),
                textStyle = KodosiType.mono.copy(color = colors.ink),
                cursorBrush = SolidColor(colors.accent),
                keyboardOptions = KeyboardOptions(autoCorrectEnabled = false),
                modifier = Modifier.weight(1f).semantics { contentDescription = label },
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
