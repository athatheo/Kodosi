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

@Composable
internal fun AgentViews(model: AppModel, launchers: List<Launcher>, states: List<LauncherState>) {
    val scope = rememberCoroutineScope()
    val view = states.flatMap { it.views }.toSet().singleOrNull()
    val note = when (view) {
        true -> R.string.opens_in_chat_detail
        false -> R.string.opens_in_terminal_detail
        null -> R.string.view_varies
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
