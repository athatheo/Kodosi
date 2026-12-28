package com.kodosi.mobile.projects

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.launcher.ComputerPicker
import com.kodosi.mobile.launcher.FolderPage
import com.kodosi.mobile.launcher.FolderStep
import com.kodosi.mobile.launcher.SheetHead
import com.kodosi.mobile.sessions.RuntimeSession
import com.kodosi.mobile.ui.ActionIcon
import com.kodosi.mobile.ui.AgentMark
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.CheckRow
import com.kodosi.mobile.ui.EmptyState
import com.kodosi.mobile.ui.KodosiButton
import com.kodosi.mobile.ui.KodosiField
import com.kodosi.mobile.ui.KodosiSheet
import com.kodosi.mobile.ui.KodosiTextButton
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.ListButton
import com.kodosi.mobile.ui.ListGroup
import com.kodosi.mobile.ui.ListLine
import com.kodosi.mobile.ui.MarkActivity
import com.kodosi.mobile.ui.PageHeader
import com.kodosi.mobile.ui.PersonAvatar
import com.kodosi.mobile.ui.ProgressCaption
import com.kodosi.mobile.ui.ProjectMark
import com.kodosi.mobile.ui.PullToLoad
import com.kodosi.mobile.ui.Radius
import com.kodosi.mobile.ui.RowArrow
import com.kodosi.mobile.ui.SectionTitle
import com.kodosi.mobile.ui.SpacedRow
import com.kodosi.mobile.ui.StatusSign
import com.kodosi.mobile.ui.UnreadMarkCard
import com.kodosi.mobile.ui.WorkDialog
import com.kodosi.mobile.ui.rememberLoading
import com.kodosi.mobile.ui.rememberWakeGate
import com.kodosi.mobile.ui.rememberWork
import java.time.Instant

@Composable
fun ProjectsScreen(model: AppModel, back: (() -> Unit)?, open: (String) -> Unit) {
    val state by model.projects.state.collectAsStateWithLifecycle()
    val catalog by model.sessions.state.collectAsStateWithLifecycle()
    val account by model.account.state.collectAsStateWithLifecycle()
    val sessions = remember(catalog.sessions) { catalog.sessions.groupBy { it.projectId } }
    var creating by remember { mutableStateOf(false) }
    Column(Modifier.fillMaxSize()) {
        PageHeader(stringResource(R.string.projects), back, actions = {
            ActionIcon(AppSymbol.ADD, R.string.new_project, { creating = true })
        })
        PullToLoad(model.projects::refresh, Modifier.weight(1f)) {
            LazyVerticalGrid(
                GridCells.Adaptive(260.dp),
                Modifier.fillMaxSize().padding(horizontal = 16.dp),
                contentPadding = PaddingValues(bottom = 20.dp),
                horizontalArrangement = Arrangement.spacedBy(12.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp)
            ) {
                if (!state.loaded) {
                    item(span = { GridItemSpan(maxLineSpan) }) {
                        ProgressCaption(stringResource(R.string.loading), Modifier.padding(32.dp))
                    }
                }
                if (state.invitations.isNotEmpty()) {
                    item(span = { GridItemSpan(maxLineSpan) }) {
                        ListGroup(title = stringResource(R.string.invitations)) {
                            state.invitations.forEach { invitation ->
                                ListLine(invitation.projectName, subtitle = invitation.inviterName, leading = {
                                    ProjectMark(invitation.projectId)
                                }) {
                                    KodosiTextButton(stringResource(R.string.decline)) {
                                        model.act { model.projects.respond(invitation, false) }
                                    }
                                    KodosiTextButton(stringResource(R.string.accept)) {
                                        model.act { model.projects.respond(invitation, true) }
                                    }
                                }
                            }
                        }
                    }
                }
                if (state.loaded && state.projects.isEmpty()) {
                    item(span = { GridItemSpan(maxLineSpan) }) {
                        EmptyState(
                            stringResource(R.string.projects_empty_title),
                            stringResource(R.string.projects_empty_message)
                        ) {
                            KodosiButton(stringResource(R.string.new_project), { creating = true })
                        }
                    }
                }
                items(state.projects, key = { it.id }) { project ->
                    ProjectCard(
                        project,
                        sessions[project.id].orEmpty(),
                        state.snapshots[project.id],
                        project.ownerUserId == account.userId,
                        markUnread = { model.projects.markUnread(project.id, it) }
                    ) { open(project.id) }
                }
            }
        }
    }
    if (creating) NewProjectDialog(model, { creating = false }, open)
}

@Composable
private fun ProjectCard(
    project: Project,
    sessions: List<RuntimeSession>,
    snapshot: ProjectSnapshot?,
    own: Boolean,
    markUnread: (unread: Boolean) -> Unit,
    open: () -> Unit
) {
    val colors = KodosiTheme.colors
    val last = snapshot?.messages?.lastOrNull()
    UnreadMarkCard(project.unread, markUnread, open, Modifier.fillMaxWidth(), radius = Radius.xl) {
        Column(Modifier.padding(16.dp).heightIn(min = 132.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.Top) {
                ProjectMark(project.id, 44.dp)
                Spacer(Modifier.weight(1f))
                if (project.unread) {
                    Box(Modifier.padding(top = 5.dp).size(7.dp).background(colors.accent, CircleShape))
                } else if (own) {
                    Text(stringResource(R.string.yours), style = KodosiType.caption, color = colors.inkFaint)
                }
            }
            Text(
                project.name,
                style = KodosiType.headline,
                color = colors.ink,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis
            )
            if (snapshot != null) {
                SpacedRow(8.dp) {
                    val preview = when {
                        last == null -> stringResource(R.string.no_messages)
                        last.deleted -> stringResource(R.string.message_deleted)
                        else -> "${last.agent ?: last.authorName}: ${last.text.lineSequence().joinToString(" ")}"
                    }
                    Text(
                        preview,
                        Modifier.weight(1f),
                        style = KodosiType.footnote,
                        color = colors.inkMuted,
                        maxLines = 2,
                        overflow = TextOverflow.Ellipsis
                    )
                    sessions.firstOrNull { it.needsYou }?.sign?.let { StatusSign(it, 13.dp) }
                        ?: last?.let {
                            Text(projectTime(it.createdAt), style = KodosiType.caption, color = colors.inkFaint)
                        }
                }
            }
            SpacedRow(7.dp) {
                Row(horizontalArrangement = Arrangement.spacedBy((-4).dp)) {
                    sessions.distinctBy { it.agent to it.programAccount }.take(3).forEach {
                        AgentMark(
                            it,
                            18.dp,
                            activity = if (it.isWorking) MarkActivity.WORKING else MarkActivity.AWAKE
                        )
                    }
                }
                Text(
                    if (sessions.isEmpty()) {
                        stringResource(R.string.no_sessions_yet)
                    } else {
                        pluralStringResource(R.plurals.session_count, sessions.size, sessions.size)
                    },
                    style = KodosiType.caption,
                    color = colors.inkFaint
                )
                if (sessions.any { it.isWorking }) {
                    Text(stringResource(R.string.working), style = KodosiType.caption, color = colors.inkMuted)
                }
            }
        }
    }
}

@Composable
internal fun projectTime(stamp: String): String {
    val context = LocalContext.current
    val configuration = LocalConfiguration.current
    return remember(stamp, configuration) {
        runCatching {
            val time = Instant.parse(stamp).toEpochMilli()
            android.text.format.DateUtils.formatDateTime(
                context,
                time,
                if (android.text.format.DateUtils.isToday(time)) {
                    android.text.format.DateUtils.FORMAT_SHOW_TIME
                } else {
                    android.text.format.DateUtils.FORMAT_SHOW_DATE or android.text.format.DateUtils.FORMAT_ABBREV_MONTH
                }
            )
        }.getOrDefault("")
    }
}

@Composable
private fun NewProjectDialog(model: AppModel, close: () -> Unit, open: (String) -> Unit) {
    val name = rememberTextFieldState()
    var inviting by remember { mutableStateOf<Set<String>>(emptySet()) }
    val work = rememberWork()
    val people by model.people.state.collectAsStateWithLifecycle()
    val account by model.account.state.collectAsStateWithLifecycle()
    var created by remember { mutableStateOf<String?>(null) }
    var attempted by remember { mutableStateOf<String?>(null) }
    var folder by remember { mutableStateOf<ProjectFolder?>(null) }
    var browsing by remember { mutableStateOf(false) }
    val online = account.computers
    val first = online.firstOrNull { it.deviceId == model.preferences.launchComputer } ?: online.firstOrNull()
    val computer = folder?.computer ?: first?.deviceId
    WorkDialog(
        stringResource(R.string.new_project),
        stringResource(if (created == null) R.string.create else R.string.try_again),
        work,
        close,
        start = {
            work.start {
                val id = created ?: model.projects.create(name.text.toString()).also { created = it }
                val selected = folder
                attempted?.takeIf { it != selected?.computer }?.let { model.launcher(it).setProjectFolder(id, null) }
                attempted = selected?.computer
                if (selected != null) model.launcher(selected.computer).setProjectFolder(id, selected.path)
                for (friend in inviting) model.runAction { model.projects.invite(id, friend) }
                close()
                open(id)
            }
        },
        ready = name.text.isNotBlank() && (folder == null || online.any { it.deviceId == computer })
    ) {
        KodosiField(
            name,
            enabled = !work.busy && created == null,
            label = stringResource(R.string.name),
            lineLimits = TextFieldLineLimits.SingleLine
        )
        if (computer != null) {
            ListButton(onClick = { browsing = true }, enabled = !work.busy) {
                ListLine(
                    stringResource(R.string.default_folder),
                    subtitle = folder?.let {
                        val launcher by model.launcher(it.computer).state.collectAsStateWithLifecycle()
                        val path = launcher.folders?.shown(it.path) ?: it.path
                        listOfNotNull(account.power[it.computer]?.label, path).joinToString("  ")
                    },
                    leading = { AppIcon(AppSymbol.FOLDER) }
                ) {
                    if (folder == null) {
                        RowArrow()
                    } else {
                        ActionIcon(AppSymbol.CLOSE, R.string.remove, { folder = null }, enabled = !work.busy)
                    }
                }
            }
        }
        if (people.friends.isNotEmpty()) SectionTitle(stringResource(R.string.invite_friends))
        people.friends.forEach { person ->
            CheckRow(person.name, person.userId in inviting, {
                inviting = if (it) inviting + person.userId else inviting - person.userId
            }, enabled = !work.busy, leading = { PersonAvatar(person.name, person.userId) })
        }
    }
    if (browsing && computer != null) {
        ProjectFolderSheet(model, computer, folder, { browsing = false }) {
            folder = it
            browsing = false
        }
    }
}

private data class ProjectFolder(val computer: String, val path: String)

@Composable
private fun ProjectFolderSheet(
    model: AppModel,
    initial: String,
    current: ProjectFolder?,
    dismiss: () -> Unit,
    pick: (ProjectFolder) -> Unit
) {
    val account by model.account.state.collectAsStateWithLifecycle()
    var computer by remember { mutableStateOf(initial) }
    val wake = rememberWakeGate(model.preferences)
    KodosiSheet(dismiss) { close ->
        Column(Modifier.fillMaxWidth().imePadding().fillMaxHeight(0.94f)) {
            key(computer) {
                val launcher = model.launcher(computer)
                val state by launcher.state.collectAsStateWithLifecycle()
                val online = account.computers.any { it.deviceId == computer }
                val loading = rememberLoading(online) { if (online) launcher.folders() }
                var browse by remember { mutableStateOf(false) }
                val recent = !browse && state.folders?.recent?.isEmpty() != true
                val back = { if (browse) browse = false else close() }
                BackHandler(browse, back)
                val page = if (recent) FolderPage.RECENTS else FolderPage.BROWSE
                SheetHead(page, account.power[computer]?.label, back, true, close)
                ComputerPicker(account, computer, true, { id -> wake { model.account.wakeComputer(id) } }) {
                    computer = it
                }
                if (online) {
                    val selected = current?.takeIf { it.computer == computer }?.path
                    FolderStep(selected, launcher, recent, loading, { browse = true }) {
                        pick(ProjectFolder(computer, it))
                    }
                }
            }
        }
    }
}
