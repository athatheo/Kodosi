package com.kodosi.mobile.projects

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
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
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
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
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.sessions.RuntimeSession
import com.kodosi.mobile.sessions.sign
import com.kodosi.mobile.ui.ActionIcon
import com.kodosi.mobile.ui.AgentMark
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.CheckRow
import com.kodosi.mobile.ui.EmptyState
import com.kodosi.mobile.ui.ErrorNote
import com.kodosi.mobile.ui.KodosiButton
import com.kodosi.mobile.ui.KodosiDialog
import com.kodosi.mobile.ui.KodosiField
import com.kodosi.mobile.ui.KodosiTextButton
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.ListGroup
import com.kodosi.mobile.ui.ListLine
import com.kodosi.mobile.ui.MarkActivity
import com.kodosi.mobile.ui.PageHeader
import com.kodosi.mobile.ui.PersonAvatar
import com.kodosi.mobile.ui.ProgressCaption
import com.kodosi.mobile.ui.ProjectMark
import com.kodosi.mobile.ui.Radius
import com.kodosi.mobile.ui.SectionTitle
import com.kodosi.mobile.ui.StatusSign
import com.kodosi.mobile.ui.UnreadMarkCard
import java.time.Instant
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch

@Composable
fun ProjectsScreen(model: AppModel, back: (() -> Unit)?, open: (String) -> Unit) {
    val state by model.projects.state.collectAsStateWithLifecycle()
    val terminals by model.terminals.state.collectAsStateWithLifecycle()
    val account by model.account.state.collectAsStateWithLifecycle()
    var creating by remember { mutableStateOf(false) }
    val scope = rememberCoroutineScope()
    Column(Modifier.fillMaxSize()) {
        PageHeader(stringResource(R.string.projects), back, actions = {
            ActionIcon(AppSymbol.REFRESH, R.string.refresh, model.projects::refresh)
            ActionIcon(AppSymbol.ADD, R.string.new_project, { creating = true })
        })
        LazyVerticalGrid(
            GridCells.Adaptive(260.dp),
            Modifier.weight(1f).padding(horizontal = 16.dp),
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
                                KodosiTextButton(onClick = {
                                    scope.launch { model.runAction { model.projects.respond(invitation, false) } }
                                }) { Text(stringResource(R.string.decline)) }
                                KodosiTextButton(onClick = {
                                    scope.launch { model.runAction { model.projects.respond(invitation, true) } }
                                }) { Text(stringResource(R.string.accept)) }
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
                    terminals.sessions.filter { it.projectId == project.id },
                    state.snapshots[project.id],
                    project.ownerUserId == account.userId,
                    project.unread || project.id in state.unread,
                    markUnread = { model.projects.markUnread(project.id, it) }
                ) { open(project.id) }
            }
            if (state.truncated) {
                item(span = { GridItemSpan(maxLineSpan) }) {
                    Text(
                        stringResource(R.string.projects_truncated),
                        color = KodosiTheme.colors.inkMuted,
                        modifier = Modifier.padding(16.dp)
                    )
                }
            }
        }
    }
    if (creating) NewProjectDialog(model, dismiss = { creating = false }, open = open)
}

@Composable
private fun ProjectCard(
    project: Project,
    sessions: List<RuntimeSession>,
    snapshot: ProjectSnapshot?,
    own: Boolean,
    unread: Boolean,
    markUnread: (unread: Boolean) -> Unit,
    open: () -> Unit
) {
    val colors = KodosiTheme.colors
    val last = snapshot?.messages?.lastOrNull()
    UnreadMarkCard(unread, markUnread, open, Modifier.fillMaxWidth(), radius = Radius.xl) {
        Column(Modifier.padding(16.dp).heightIn(min = 132.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.Top) {
                ProjectMark(project.id, 44.dp)
                Spacer(Modifier.weight(1f))
                if (unread) {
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
            if (last != null || snapshot != null) {
                Row(
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    val preview = last?.let {
                        "${it.agent ?: it.authorName}: ${it.text.lineSequence().joinToString(" ")}"
                    } ?: stringResource(R.string.no_messages)
                    Text(
                        preview,
                        Modifier.weight(1f),
                        style = KodosiType.footnote,
                        color = colors.inkMuted,
                        maxLines = 2,
                        overflow = TextOverflow.Ellipsis
                    )
                    sessions.firstOrNull { it.needsUser }?.sign()?.let { StatusSign(it, 13.dp) }
                        ?: last?.let {
                            Text(projectTime(it.createdAt), style = KodosiType.caption, color = colors.inkFaint)
                        }
                }
            }
            Row(horizontalArrangement = Arrangement.spacedBy(7.dp), verticalAlignment = Alignment.CenterVertically) {
                Row(horizontalArrangement = Arrangement.spacedBy((-4).dp)) {
                    sessions.distinctBy { it.agent to it.programAccount }.take(3).forEach {
                        AgentMark(
                            it.agent,
                            18.dp,
                            account = it.programAccount,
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
private fun NewProjectDialog(model: AppModel, dismiss: () -> Unit, open: (String) -> Unit) {
    val name = rememberTextFieldState()
    var inviting by remember { mutableStateOf<Set<String>>(emptySet()) }
    var busy by remember { mutableStateOf(false) }
    var failure by remember { mutableStateOf<String?>(null) }
    val people by model.people.state.collectAsStateWithLifecycle()
    val scope = rememberCoroutineScope()
    KodosiDialog(
        onDismissRequest = { if (!busy) dismiss() },
        title = { Text(stringResource(R.string.new_project)) },
        text = {
            LazyColumn(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                item {
                    KodosiField(
                        name,
                        label = stringResource(R.string.name),
                        lineLimits = TextFieldLineLimits.SingleLine
                    )
                }
                if (people.friends.isNotEmpty()) item { SectionTitle(stringResource(R.string.invite_friends)) }
                items(people.friends, key = { it.userId }) { person ->
                    CheckRow(person.name, person.userId in inviting, {
                        inviting = if (it) inviting + person.userId else inviting - person.userId
                    }, enabled = !busy, leading = { PersonAvatar(person.name, person.userId) })
                }
                failure?.let { item { ErrorNote(it) } }
                if (busy) item { ProgressCaption(stringResource(R.string.working)) }
            }
        },
        confirmButton = {
            KodosiButton(
                enabled = name.text.isNotBlank() &&
                    name.text.toString().trim().encodeToByteArray().size <= 128 &&
                    !busy,
                onClick = {
                    busy = true
                    scope.launch {
                        try {
                            val id = model.projects.create(name.text.toString())
                            for (friend in inviting) {
                                model.runAction {
                                    model.commands.request(
                                        "project.invite",
                                        fields(
                                            "projectId" to id,
                                            "userId" to friend
                                        )
                                    )
                                }
                            }
                            dismiss()
                            open(id)
                        } catch (cancelled: CancellationException) {
                            throw cancelled
                        } catch (error: Exception) {
                            failure = error.localizedMessage
                        } finally {
                            busy = false
                        }
                    }
                }
            ) { Text(stringResource(R.string.create)) }
        },
        dismissButton = {
            KodosiTextButton(enabled = !busy, onClick = dismiss) { Text(stringResource(R.string.cancel)) }
        }
    )
}
