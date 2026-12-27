package com.kodosi.mobile.launcher

import androidx.compose.runtime.Composable
import androidx.compose.ui.res.stringResource
import com.kodosi.mobile.R
import com.kodosi.mobile.sessions.AgentKind
import com.kodosi.mobile.ui.AppSymbol

@Composable
internal fun openingDetail(ownChat: Boolean, chat: Boolean): String = stringResource(
    when {
        ownChat && chat -> R.string.opens_in_own_chat_detail
        ownChat -> R.string.opens_in_own_terminal_detail
        chat -> R.string.opens_in_chat_detail
        else -> R.string.opens_in_terminal_detail
    }
)

internal val AgentPermissions.symbol: AppSymbol
    get() = when (this) {
        AgentPermissions.ASK -> AppSymbol.ASK
        AgentPermissions.AUTO -> AppSymbol.WAND
        AgentPermissions.UNRESTRICTED -> AppSymbol.UNRESTRICTED
    }

@Composable
internal fun AgentPermissions.label(): String = stringResource(
    when (this) {
        AgentPermissions.ASK -> R.string.agent_ask
        AgentPermissions.AUTO -> R.string.agent_auto
        AgentPermissions.UNRESTRICTED -> R.string.agent_unrestricted
    }
)

@Composable
internal fun AgentPermissions.detail(agent: AgentKind): String = stringResource(
    when (this) {
        AgentPermissions.ASK -> R.string.agent_ask_detail

        AgentPermissions.UNRESTRICTED -> R.string.agent_unrestricted_detail

        AgentPermissions.AUTO -> when (agent) {
            AgentKind.CLAUDE, AgentKind.CODEX, AgentKind.COPILOT -> R.string.agent_auto_check_detail
            AgentKind.ANTIGRAVITY -> R.string.agent_auto_safe_detail
            else -> R.string.agent_auto_detail
        }
    }
)

@Composable
internal fun AgentOutput.label(): String = stringResource(
    when (this) {
        AgentOutput.QUIET -> R.string.agent_quiet
        AgentOutput.STANDARD -> R.string.agent_standard
        AgentOutput.DETAILED -> R.string.agent_detailed
    }
)

@Composable
internal fun AgentOutput.detail(): String = stringResource(
    when (this) {
        AgentOutput.QUIET -> R.string.agent_quiet_detail
        AgentOutput.STANDARD -> R.string.agent_standard_detail
        AgentOutput.DETAILED -> R.string.agent_detailed_detail
    }
)

@Composable
internal fun effortLabel(id: String): String = when (id) {
    "none" -> stringResource(R.string.agent_effort_none)
    "minimal" -> stringResource(R.string.agent_effort_minimal)
    "low" -> stringResource(R.string.agent_effort_low)
    "medium" -> stringResource(R.string.agent_effort_medium)
    "high" -> stringResource(R.string.agent_effort_high)
    "xhigh" -> stringResource(R.string.agent_effort_xhigh)
    "max" -> stringResource(R.string.agent_effort_max)
    "ultra" -> stringResource(R.string.agent_effort_ultra)
    "persistent" -> stringResource(R.string.agent_effort_persistent)
    else -> id
}
