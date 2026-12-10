package com.kodosi.mobile.share

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.SheetValue
import androidx.compose.material3.Text
import androidx.compose.material3.rememberBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.dosi.DosiComputer
import com.kodosi.mobile.dosi.computer
import com.kodosi.mobile.dosi.computers
import com.kodosi.mobile.sessions.RuntimeSession
import com.kodosi.mobile.ui.ActionIcon
import com.kodosi.mobile.ui.AgentMark
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.ErrorNote
import com.kodosi.mobile.ui.KodosiField
import com.kodosi.mobile.ui.KodosiMenu
import com.kodosi.mobile.ui.KodosiMenuItem
import com.kodosi.mobile.ui.KodosiSheet
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.Radius
import com.kodosi.mobile.ui.raised

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun ShareSheet(
    model: AppModel,
    share: IncomingShare,
    sending: ShareDestination?,
    failure: String?,
    onSend: (ShareDestination, String) -> Unit,
    onDismiss: () -> Unit
) {
    val colors = KodosiTheme.colors
    val account by model.account.state.collectAsStateWithLifecycle()
    val dosi by model.dosi.state.collectAsStateWithLifecycle()
    val catalog by model.sessions.state.collectAsStateWithLifecycle()
    val computers = remember(dosi, account) { dosi.computers(account) }
    var chosenDevice by remember(share) { mutableStateOf(dosi.computer(account)?.device) }
    val computer = computers.firstOrNull { it.device == chosenDevice } ?: dosi.computer(account)
    var choosingComputer by remember { mutableStateOf(false) }
    val note = rememberTextFieldState()
    val preferredSessionId = (share.directDestination as? ShareDestination.Session)?.id
    val sessions = remember(catalog.sessions, preferredSessionId) {
        catalog.sessions
            .filter { !it.hidden && !it.dosi && it.canOpen && it.status != RuntimeSession.Status.OFFLINE }
            .sortedWith(
                compareByDescending<RuntimeSession> { it.id == preferredSessionId }
                    .thenByDescending { it.isOwner }
                    .thenByDescending { it.needsUser }
                    .thenBy(String.CASE_INSENSITIVE_ORDER) { it.name }
            )
    }
    val sheetState = rememberBottomSheetState(initialValue = SheetValue.Hidden)
    val preview = buildList {
        if (share.streams.isNotEmpty()) {
            add(pluralStringResource(R.plurals.share_items_count, share.streams.size, share.streams.size))
        }
        if (share.text.isNotEmpty()) {
            add(share.text)
        }
    }.joinToString(" · ")

    KodosiSheet(
        onDismissRequest = { if (sending == null) onDismiss() },
        sheetState = sheetState,
        sheetGesturesEnabled = sending == null
    ) {
        Column(
            Modifier
                .fillMaxWidth()
                .navigationBarsPadding()
                .padding(horizontal = 16.dp)
                .padding(bottom = 16.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp)
        ) {
            Row(
                Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically
            ) {
                Text(
                    stringResource(R.string.share_send_title),
                    style = KodosiType.title,
                    color = colors.ink,
                    modifier = Modifier.weight(1f)
                )
                ActionIcon(AppSymbol.CLOSE, R.string.close, onDismiss, enabled = sending == null)
            }
            if (preview.isNotEmpty()) {
                Text(
                    preview,
                    style = KodosiType.footnote,
                    color = colors.inkMuted,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis
                )
            }
            KodosiField(
                state = note,
                modifier = Modifier.fillMaxWidth(),
                placeholder = stringResource(R.string.share_add_message),
                enabled = sending == null,
                lineLimits = TextFieldLineLimits.MultiLine(1, 3),
                compact = true
            )
            failure?.let { ErrorNote(it) }
            LazyColumn(
                Modifier
                    .fillMaxWidth()
                    .heightIn(max = 360.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp)
            ) {
                item(key = "dosi") {
                    DosiTargetRow(
                        computer = computer,
                        computers = computers,
                        choosing = choosingComputer,
                        sending = sending is ShareDestination.Dosi,
                        enabled = sending == null,
                        onChoose = { choosingComputer = it },
                        onPickComputer = {
                            chosenDevice = it.device
                            choosingComputer = false
                        },
                        onSend = { onSend(ShareDestination.Dosi(computer?.device), note.text.toString()) }
                    )
                }
                if (sessions.isNotEmpty()) {
                    item(key = "sessions-header") {
                        Text(
                            stringResource(R.string.sessions),
                            style = KodosiType.footnote,
                            color = colors.inkMuted,
                            modifier = Modifier.padding(top = 4.dp, start = 4.dp)
                        )
                    }
                    items(sessions, key = { it.id }) { session ->
                        SessionTargetRow(
                            session = session,
                            sending = sending == ShareDestination.Session(session.id),
                            enabled = sending == null,
                            onSend = { onSend(ShareDestination.Session(session.id), note.text.toString()) }
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun DosiTargetRow(
    computer: DosiComputer?,
    computers: List<DosiComputer>,
    choosing: Boolean,
    sending: Boolean,
    enabled: Boolean,
    onChoose: (Boolean) -> Unit,
    onPickComputer: (DosiComputer) -> Unit,
    onSend: () -> Unit
) {
    val colors = KodosiTheme.colors
    val shape = RoundedCornerShape(Radius.md)
    Row(
        Modifier
            .fillMaxWidth()
            .raised(colors, shape, fill = colors.lifted)
            .clip(shape)
            .clickable(enabled = enabled, onClick = onSend)
            .padding(horizontal = 12.dp, vertical = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp)
    ) {
        AppIcon(AppSymbol.DOSI, Modifier.size(22.dp), tint = colors.accentStrong)
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Text(
                stringResource(R.string.dosi),
                style = KodosiType.body,
                color = colors.ink,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis
            )
            computer?.let {
                Text(
                    it.name,
                    style = KodosiType.footnote,
                    color = colors.inkMuted,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis
                )
            }
        }
        if (computers.size > 1) {
            Box {
                ActionIcon(AppSymbol.COMPUTER, R.string.share_choose_computer, { onChoose(true) }, enabled = enabled)
                KodosiMenu(choosing, onDismissRequest = { onChoose(false) }) {
                    computers.forEach { option ->
                        KodosiMenuItem(
                            text = { Text(option.name) },
                            onClick = { onPickComputer(option) }
                        )
                    }
                }
            }
        }
        if (sending) {
            CircularProgressIndicator(Modifier.size(18.dp), strokeWidth = 2.dp, color = colors.accentStrong)
        } else {
            AppIcon(AppSymbol.SEND, Modifier.size(18.dp), tint = colors.accentStrong)
        }
    }
}

@Composable
private fun SessionTargetRow(session: RuntimeSession, sending: Boolean, enabled: Boolean, onSend: () -> Unit) {
    val colors = KodosiTheme.colors
    val shape = RoundedCornerShape(Radius.md)
    val subtitle = listOfNotNull(
        session.program?.takeIf { session.agent.isAgent && it.isNotBlank() },
        session.hostName?.takeIf { it.isNotBlank() }
    ).joinToString(" · ").ifEmpty { session.folderName.orEmpty() }
    Row(
        Modifier
            .fillMaxWidth()
            .raised(colors, shape, fill = colors.lifted)
            .clip(shape)
            .clickable(enabled = enabled, onClick = onSend)
            .padding(horizontal = 12.dp, vertical = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp)
    ) {
        if (session.agent.isAgent) {
            AgentMark(session.agent, 22.dp, account = session.programAccount)
        } else {
            AppIcon(AppSymbol.TERMINAL, Modifier.size(22.dp), tint = colors.inkMuted)
        }
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Text(
                session.name,
                style = KodosiType.body,
                color = colors.ink,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis
            )
            if (subtitle.isNotEmpty()) {
                Text(
                    subtitle,
                    style = KodosiType.footnote,
                    color = colors.inkMuted,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis
                )
            }
        }
        Spacer(Modifier.size(0.dp))
        if (sending) {
            CircularProgressIndicator(Modifier.size(18.dp), strokeWidth = 2.dp, color = colors.accentStrong)
        } else {
            AppIcon(AppSymbol.SEND, Modifier.size(18.dp), tint = colors.accentStrong)
        }
    }
}
