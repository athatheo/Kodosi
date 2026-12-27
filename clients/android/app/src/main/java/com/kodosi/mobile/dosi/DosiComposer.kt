package com.kodosi.mobile.dosi

import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsFocusedAsState
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.account.AccountState
import com.kodosi.mobile.chat.ChatPeer
import com.kodosi.mobile.chat.dock.ChatMentionMatch
import com.kodosi.mobile.chat.dock.ChatPeerList
import com.kodosi.mobile.chat.dock.DockAttachments
import com.kodosi.mobile.sessions.RuntimeSession
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.ButtonKind
import com.kodosi.mobile.ui.ButtonSize
import com.kodosi.mobile.ui.KodosiButton
import com.kodosi.mobile.ui.KodosiMenu
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.MessageComposer
import com.kodosi.mobile.ui.compactWindow
import com.kodosi.mobile.ui.rememberLowerKeyboard

@Composable
internal fun DosiComposer(
    model: AppModel,
    state: DosiState,
    account: AccountState,
    attachments: DockAttachments,
    field: FocusRequester,
    typing: MutableInteractionSource,
    talk: () -> Unit
) {
    val draft = model.dosi.draft
    val composing by typing.collectIsFocusedAsState()
    val lowerKeyboard = rememberLowerKeyboard()
    val compact = compactWindow()
    MessageComposer(
        draft.words,
        draft.sending,
        focusRequester = field,
        placeholder = stringResource(R.string.ask_dosi),
        stop = (model.dosi::stop).takeIf { state.status.busy },
        interaction = typing,
        leading = {
            Box(Modifier.size(44.dp), Alignment.Center) {
                DosiFace(state.mood(listening = composing), 24.dp)
            }
        },
        send = {
            if (!model.lock.locked.value && model.dosi.draft === draft) {
                model.dosi.submit(model.account.state.value)
                if (compact) lowerKeyboard()
            }
        },
        attachments = attachments.composer(
            enabled = !draft.sending,
            sendable = attachments.attached.isNotEmpty(),
            ready = attachments.preparing == 0 && model.dosi.canSubmit(account)
        ),
        talk = talk.takeIf { model.dosiTalk.available && state.talkComputer(account) != null }
    )
}

/** Which computer answers. */
@Composable
internal fun DosiComputers(
    computers: List<DosiComputer>,
    computer: DosiComputer?,
    reachable: Boolean,
    enabled: Boolean,
    pick: (DosiComputer) -> Unit,
    modifier: Modifier = Modifier
) {
    var choosing by remember { mutableStateOf(false) }
    Box(modifier.fillMaxWidth()) {
        KodosiButton(
            { choosing = true },
            kind = ButtonKind.SECONDARY,
            size = ButtonSize.SMALL,
            enabled = enabled
        ) {
            AppIcon(if (reachable || computer == null) AppSymbol.COMPUTER else AppSymbol.OFFLINE)
            Spacer(Modifier.width(6.dp))
            Text(
                when {
                    computer == null -> stringResource(R.string.choose_computer)
                    reachable -> computer.name
                    else -> "${computer.name} \u00b7 ${stringResource(R.string.not_connected)}"
                },
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f, fill = false)
            )
            if (computers.size > 1 || computer == null) {
                Spacer(Modifier.width(6.dp))
                AppIcon(AppSymbol.CHEVRONS, tint = KodosiTheme.colors.inkFaint)
            }
        }
        KodosiMenu(choosing, { choosing = false }) {
            computers.forEach { option -> Item(option.name) { pick(option) } }
        }
    }
}

@Composable
internal fun DosiMentions(model: AppModel, draft: TextFieldState) {
    if (!draft.selection.collapsed) return
    val query = ChatMentionMatch.query(draft.text, draft.selection.end) ?: return
    val catalog by model.sessions.state.collectAsStateWithLifecycle()
    val peers = remember(catalog.sessions) { catalog.sessions.mapNotNull(RuntimeSession::dosiMention) }
    val matches = remember(peers, query) { ChatMentionMatch.peers(peers, query) }
    if (matches.isNotEmpty()) {
        ChatPeerList(
            matches,
            pick = { peer ->
                if (model.sessions.session(peer.terminal)?.dosiMention() == peer) ChatMentionMatch.complete(draft, peer)
            },
            modifier = Modifier.padding(horizontal = 10.dp)
        )
    }
}

internal fun RuntimeSession.dosiMention(): ChatPeer? =
    if (canMention) ChatPeer(id, name, program.orEmpty(), hostName.orEmpty()) else null
