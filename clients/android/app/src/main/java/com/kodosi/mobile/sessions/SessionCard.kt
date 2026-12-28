package com.kodosi.mobile.sessions

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.people.Person
import com.kodosi.mobile.ui.AgentMark
import com.kodosi.mobile.ui.AvatarStack
import com.kodosi.mobile.ui.HelperMarks
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.MarkActivity
import com.kodosi.mobile.ui.OneLine
import com.kodosi.mobile.ui.PersonAvatar
import com.kodosi.mobile.ui.ShareBadge
import com.kodosi.mobile.ui.SpacedRow
import com.kodosi.mobile.ui.StatusSign
import com.kodosi.mobile.ui.UnreadMarkCard
import com.kodosi.mobile.ui.agentLabel
import com.kodosi.mobile.ui.raised

@Composable
fun SessionCard(
    session: RuntimeSession,
    summaryFirst: Boolean,
    viewers: List<Person>,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    inProject: Boolean = false,
    showsFolder: Boolean = true,
    markUnread: ((unread: Boolean) -> Unit)? = null
) {
    val colors = KodosiTheme.colors
    UnreadMarkCard(session.unseen, markUnread, onClick, modifier.fillMaxWidth()) {
        Row(
            verticalAlignment = Alignment.CenterVertically,
            modifier = Modifier.heightIn(min = 68.dp).padding(horizontal = 14.dp, vertical = 10.dp)
        ) {
            Box {
                AgentMark(
                    session,
                    34.dp,
                    activity = when {
                        session.isWorking -> MarkActivity.WORKING
                        session.canOpen -> MarkActivity.AWAKE
                        else -> MarkActivity.ASLEEP
                    }
                )
                if (session.isShared && !inProject) {
                    ShareBadge(session.projectId, Modifier.align(Alignment.BottomEnd).offset(4.dp, 4.dp))
                }
            }
            Spacer(Modifier.width(12.dp))
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(3.dp)) {
                val (title, detail) = session.cardLines(summaryFirst)
                OneLine(title, KodosiType.subhead, if (session.canOpen) colors.ink else colors.inkMuted)
                SessionCaption(session, detail, showsFolder)
            }
            Spacer(Modifier.width(8.dp))
            SpacedRow(8.dp) {
                if (viewers.isNotEmpty()) AvatarStack(viewers, 20.dp, ring = colors.raised)
                if (session.helpers > 0) HelperMarks(session.agent, session.helpers, account = session.programAccount)
                if ((inProject || showsFolder) && !session.isOwner && session.ownerName != null) {
                    PersonAvatar(session.ownerName, session.ownerUserId ?: session.ownerName, 20.dp)
                }
                when {
                    session.sign != null -> StatusSign(session.sign, 13.dp)
                    session.isTroubled -> Box(Modifier.size(6.dp).background(colors.caution, CircleShape))
                }
            }
        }
    }
}

internal fun RuntimeSession.cardLines(summaryFirst: Boolean): Pair<String, String?> {
    val first = summary?.takeIf { summaryFirst }
    return if (first != null) first to name else name to activity
}

/** What stands below the name: why a person cannot use the session as usual, or what its agent does. */
@Composable
private fun SessionCaption(session: RuntimeSession, detail: String?, showsFolder: Boolean) {
    val colors = KodosiTheme.colors
    val condition = session.condition
    val (words, color) = when {
        condition != null -> condition.words to if (condition.wrong) colors.caution else colors.inkFaint
        detail != null -> detail to colors.inkMuted
        else -> (session.folderName.takeIf { showsFolder } ?: agentLabel(session.agent)) to colors.inkFaint
    }
    OneLine(words, KodosiType.footnote, color)
}
