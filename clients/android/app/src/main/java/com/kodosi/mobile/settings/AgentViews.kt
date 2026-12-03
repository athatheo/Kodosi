package com.kodosi.mobile.settings

import androidx.compose.runtime.Composable
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.res.stringResource
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.sessions.Launcher
import com.kodosi.mobile.sessions.LauncherState
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.IconTile
import com.kodosi.mobile.ui.ListGroup
import com.kodosi.mobile.ui.ListLine
import com.kodosi.mobile.ui.SegmentOption
import com.kodosi.mobile.ui.SegmentedPill
import com.kodosi.mobile.ui.TileTint
import kotlinx.coroutines.launch

/**
 * Where the agents that have a chat open on the person's computers that are on. A computer keeps asking at the
 * first start of such an agent until the person answers there or picks here, so nothing is picked before that.
 */
@Composable
internal fun AgentViews(model: AppModel, launchers: List<Launcher>, states: List<LauncherState>) {
    val scope = rememberCoroutineScope()
    val views = states.flatMap { it.views }.toSet()
    val view = views.singleOrNull()
    val note = when {
        views.isEmpty() -> R.string.view_asks_first
        view == true -> R.string.opens_in_chat_detail
        view == false -> R.string.opens_in_terminal_detail
        else -> R.string.view_varies
    }
    ListGroup {
        ListLine(
            stringResource(R.string.agents_open_in),
            subtitle = stringResource(note),
            leading = { IconTile(AppSymbol.AGENTS, TileTint.blue) }
        ) {
            val picked = when (view) {
                false -> 0
                true -> 1
                null -> -1
            }
            SegmentedPill(
                listOf(SegmentOption(stringResource(R.string.terminal)), SegmentOption(stringResource(R.string.chat))),
                picked
            ) { index ->
                if (index != picked) {
                    launchers.forEach { launcher ->
                        scope.launch { model.runAction { launcher.chooseView(index == 1) } }
                    }
                }
            }
        }
    }
}
