package com.kodosi.mobile.projects

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.computedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.chat.thread.MentionTarget
import com.kodosi.mobile.chat.thread.PersonWords
import com.kodosi.mobile.people.LocalReport
import com.kodosi.mobile.people.Person
import com.kodosi.mobile.people.PersonSafety
import com.kodosi.mobile.people.ReportTarget
import com.kodosi.mobile.sessions.AgentKind
import com.kodosi.mobile.sessions.RuntimeSession
import com.kodosi.mobile.ui.AgentMark
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.ConfirmDialog
import com.kodosi.mobile.ui.EmptyState
import com.kodosi.mobile.ui.ErrorNote
import com.kodosi.mobile.ui.KodosiColors
import com.kodosi.mobile.ui.KodosiTextButton
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.LatestKey
import com.kodosi.mobile.ui.Loading
import com.kodosi.mobile.ui.MenuKey
import com.kodosi.mobile.ui.MessageComposer
import com.kodosi.mobile.ui.PersonAvatar
import com.kodosi.mobile.ui.SpacedRow
import com.kodosi.mobile.ui.Unfolding
import com.kodosi.mobile.ui.emptyRow
import com.kodosi.mobile.ui.loadingRow
import com.kodosi.mobile.ui.moving
import com.kodosi.mobile.ui.personTint
import com.kodosi.mobile.ui.raised
import com.kodosi.mobile.ui.tint
import kotlinx.coroutines.launch

/** The chat of a project: its messages from the newest up, and the box for the next one. */
@Composable
internal fun ProjectConversation(
    model: AppModel,
    projectId: String,
    project: Project?,
    snapshot: ProjectSnapshot?,
    reading: Loading<Unit>,
    terminal: (String) -> Unit
) {
    val colors = KodosiTheme.colors
    val scope = rememberCoroutineScope()
    val account by model.account.state.collectAsStateWithLifecycle()
    val catalog by model.sessions.state.collectAsStateWithLifecycle()
    val sessions = catalog.sessions.filter { it.projectId == projectId }
    val members = project?.members.orEmpty()
    val targets = remember(members, sessions, account.userId, colors) {
        mentionTargets(members, sessions, account.userId, colors)
    }
    val safety = remember { PersonSafety() }
    val draft = remember(projectId, account.userId) { model.projects.draft(projectId) }
    val pending = draft.pending
    var readingOlder by remember { mutableStateOf(false) }
    val scroll = rememberLazyListState()
    val messages = snapshot?.messages.orEmpty()
    val displayed = remember(messages, pending) { if (pending == null) messages else messages + pending }
    LaunchedEffect(pending?.id) {
        if (pending != null) scroll.scrollToItem(0)
    }
    val following by remember { computedStateOf { !scroll.canScrollBackward } }
    LifecycleResumeEffect(projectId, following) {
        if (following) model.screen.project = projectId
        onPauseOrDispose { model.screen.project = null }
    }
    Column(Modifier.fillMaxSize().background(colors.sheet)) {
        LazyColumn(
            state = scroll,
            reverseLayout = true,
            modifier = Modifier.weight(1f).fillMaxWidth(),
            contentPadding = PaddingValues(16.dp),
            verticalArrangement = Arrangement.spacedBy(14.dp)
        ) {
            items(displayed.asReversed(), key = { it.id }) { message ->
                val own = message.isOwn(account.userId)
                if (message.deleted) {
                    DeletedMessage(own, Modifier.moving(this))
                } else {
                    MessageRow(message, own, targets, terminal, Modifier.moving(this)) {
                        if (message.id == pending?.id) {
                            AppIcon(
                                AppSymbol.CLOCK,
                                Modifier.padding(18.dp).size(12.dp),
                                stringResource(R.string.chat_waiting),
                                colors.inkFaint
                            )
                        } else {
                            val author = members.firstOrNull { it.userId == message.authorId }?.person
                            MessageMenu(
                                model,
                                projectId,
                                message,
                                message.deletable(account.userId),
                                author.takeIf { message.authorId != account.userId },
                                safety,
                                terminal
                            )
                        }
                    }
                }
            }
            item {
                BeforeTheMessages(snapshot, readingOlder) {
                    readingOlder = true
                    scope.launch {
                        model.runAction { model.projects.read(projectId, messages.firstOrNull()?.position) }
                        readingOlder = false
                    }
                }
            }
            loadingRow(reading.busy && snapshot == null)
            emptyRow(snapshot != null && displayed.isEmpty()) {
                EmptyState(stringResource(R.string.no_messages))
            }
        }
        LatestKey({ !following }, Modifier.align(Alignment.CenterHorizontally), project?.newMessages ?: 0) {
            scroll.animateScrollToItem(0)
        }
        Unfolding(draft.returned) { ErrorNote(it, Modifier.padding(horizontal = 12.dp)) }
        MessageComposer(
            draft.words,
            busy = pending != null,
            send = { model.projects.post(projectId) }
        )
    }
    safety.Questions(model)
}

private fun mentionTargets(
    members: List<ProjectMember>,
    sessions: List<RuntimeSession>,
    userId: String?,
    colors: KodosiColors
): List<MentionTarget> = members.map { member ->
    val ink = if (member.userId == userId) colors.accentStrong else lerp(personTint(member.userId), colors.ink, 0.25f)
    MentionTarget(listOf(member.name, member.handle), ink)
} + sessions.map { session ->
    val ink = if (session.agent.isAgent) lerp(session.agent.tint(), colors.ink, 0.2f) else colors.accentStrong
    MentionTarget(listOf(session.name), ink, session.id)
}

@Composable
private fun DeletedMessage(own: Boolean, modifier: Modifier = Modifier) {
    Text(
        stringResource(R.string.message_deleted),
        modifier.fillMaxWidth().padding(start = if (own) 48.dp else 32.dp),
        style = KodosiType.footnote,
        color = KodosiTheme.colors.inkFaint,
        fontStyle = FontStyle.Italic,
        textAlign = if (own) TextAlign.End else TextAlign.Start
    )
}

/** The top of the chat: the key for older messages, or the word that older ones are gone. */
@Composable
private fun BeforeTheMessages(snapshot: ProjectSnapshot?, reading: Boolean, read: () -> Unit) {
    if (snapshot?.hasOlder == true) {
        KodosiTextButton(stringResource(R.string.load_older), enabled = !reading, onClick = read)
    } else if (snapshot?.historyTrimmed == true && snapshot.messages.isNotEmpty()) {
        Text(
            stringResource(R.string.history_trimmed),
            style = KodosiType.footnote,
            color = KodosiTheme.colors.inkFaint
        )
    }
}

/** A message with its author, its time and beside that its [key]. */
@Composable
private fun MessageRow(
    message: ProjectMessage,
    own: Boolean,
    targets: List<MentionTarget>,
    terminal: (String) -> Unit,
    modifier: Modifier = Modifier,
    key: @Composable () -> Unit
) {
    val colors = KodosiTheme.colors
    Row(modifier.fillMaxWidth(), verticalAlignment = Alignment.Top) {
        if (own) {
            Spacer(Modifier.width(48.dp))
        } else {
            if (message.agent != null) {
                AgentMark(AgentKind.named(message.agent), 24.dp)
            } else {
                PersonAvatar(message.authorName, message.authorId, 24.dp)
            }
            Spacer(Modifier.width(8.dp))
        }
        Column(
            Modifier.weight(1f),
            horizontalAlignment = if (own) Alignment.End else Alignment.Start,
            verticalArrangement = Arrangement.spacedBy(4.dp)
        ) {
            if (!own) {
                Text(
                    message.agent?.let { "$it \u00b7 ${message.authorName}" } ?: message.authorName,
                    style = KodosiType.caption,
                    color = colors.inkMuted
                )
            }
            val shape = RoundedCornerShape(
                topStart = 14.dp,
                topEnd = 14.dp,
                bottomStart = if (own) 14.dp else 4.dp,
                bottomEnd = if (own) 4.dp else 14.dp
            )
            val fill = if (own) colors.lifted else colors.raised
            SelectionContainer {
                PersonWords(
                    message.text,
                    targets,
                    fill,
                    Modifier.widthIn(max = 640.dp).raised(colors, shape, fill = fill)
                        .padding(horizontal = 12.dp, vertical = 8.dp),
                    terminal
                )
            }
            SpacedRow(4.dp) {
                Text(projectTime(message.createdAt), style = KodosiType.caption, color = colors.inkFaint)
                key()
            }
        }
        if (!own) Spacer(Modifier.width(12.dp))
    }
}

/** What a person can do with a message, and about its [author] when that is somebody else. */
@Composable
private fun MessageMenu(
    model: AppModel,
    projectId: String,
    message: ProjectMessage,
    deletable: Boolean,
    author: Person?,
    safety: PersonSafety,
    terminal: (String) -> Unit
) {
    var deleting by remember { mutableStateOf(false) }
    val report = LocalReport.current
    MenuKey(AppSymbol.MORE, R.string.more, face = 22.dp) {
        Item(stringResource(R.string.create_task)) {
            model.act { model.projects.createTask(projectId, message) }
        }
        message.terminalId?.let { id -> Item(stringResource(R.string.sessions)) { terminal(id) } }
        if (deletable) {
            Item(stringResource(R.string.delete_message), danger = true) { deleting = true }
        }
        if (!deletable) {
            Item(stringResource(R.string.report_more)) {
                report(ReportTarget.Message(projectId, message.id, message.text))
            }
        }
        author?.let { person ->
            Item(stringResource(R.string.block), danger = true) { safety.block(person) }
        }
    }
    if (deleting) {
        ConfirmDialog(
            stringResource(R.string.delete_message_title),
            stringResource(R.string.delete_message_notice),
            stringResource(R.string.delete_message),
            { deleting = false },
            destructive = true
        ) { model.act { model.projects.delete(projectId, message) } }
    }
}
