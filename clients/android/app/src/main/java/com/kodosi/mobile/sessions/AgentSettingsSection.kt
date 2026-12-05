package com.kodosi.mobile.sessions

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.runtime.RuntimeJson
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.runtime.flag
import com.kodosi.mobile.runtime.objects
import com.kodosi.mobile.runtime.string
import com.kodosi.mobile.runtime.value
import com.kodosi.mobile.ui.AgentMark
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.ErrorNote
import com.kodosi.mobile.ui.KodosiTextButton
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.ListLine
import com.kodosi.mobile.ui.MenuPicker
import com.kodosi.mobile.ui.ProgressCaption
import com.kodosi.mobile.ui.SwitchRow
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonObject

internal class AgentModels(
    val models: List<AgentModel>?,
    val efforts: List<String>,
    val failure: String?,
    val listed: Boolean,
    val asking: Boolean,
    val retry: () -> Unit,
    val ask: () -> Unit
) {
    fun levels(model: String?): List<String> = models.orEmpty().levels(model, efforts)

    fun contexts(model: String?): List<ModelContext> = models.orEmpty().contexts(model)
}

@Composable
internal fun rememberAgentModels(model: AppModel, session: RuntimeSession, load: Boolean): AgentModels {
    val reads = load && session.isOwner && session.hostDeviceId != null
    var models by remember(session.id, session.program) { mutableStateOf<List<AgentModel>?>(null) }
    var efforts by remember(session.id, session.program) { mutableStateOf(emptyList<String>()) }
    var failure by remember(session.id, session.program) { mutableStateOf<String?>(null) }
    var listed by remember(session.id, session.program) { mutableStateOf(true) }
    var asked by remember(session.id, session.program) { mutableStateOf(false) }
    var asking by remember(session.id, session.program) { mutableStateOf(false) }
    var attempt by remember { mutableIntStateOf(0) }
    LaunchedEffect(session.id, session.program, reads, attempt) {
        if (!reads) return@LaunchedEffect
        val ask = asked
        asked = false
        asking = ask
        failure = null
        try {
            val result = model.commands.request(
                "provider.agentModels",
                fields("computer" to session.hostDeviceId, "agent" to session.agent.name.lowercase(), "ask" to ask)
            ).value<JsonObject>("result")
            models = result.objects("models").map { RuntimeJson.decodeFromJsonElement(AgentModel.serializer(), it) }
            efforts = result.objects("efforts").mapNotNull { it.string("id") }
            listed = result.flag("listed")
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (error: Exception) {
            failure = error.localizedMessage ?: model.words.didNotWork
        } finally {
            if (ask) asking = false
        }
    }
    return AgentModels(models.takeIf { reads }, efforts, failure.takeIf { reads }, listed, asking, { attempt++ }) {
        if (!asking) {
            asked = true
            attempt++
        }
    }
}

internal fun RuntimeSession.changesAgent(): Boolean {
    val live = programLive ?: return false
    return canControl && (readsModels(live) || live.fast || live.permissions.isNotEmpty())
}

private fun RuntimeSession.readsModels(live: AgentLive) =
    isOwner && hostDeviceId != null && (live.model || live.effort || live.context)

@Composable
internal fun AgentSettingsSection(model: AppModel, session: RuntimeSession) {
    val live = session.programLive ?: return
    if (!session.changesAgent()) return
    val readsModels = session.readsModels(live)
    val pending = session.programPending ?: AgentSettings()
    val current = (session.programSettings ?: AgentSettings()).applying(pending)
    val scope = rememberCoroutineScope()
    val loaded = rememberAgentModels(model, session, readsModels)
    val models = loaded.models
    val contexts = loaded.contexts(current.model)
    var failure by remember(session.id, session.program) { mutableStateOf<String?>(null) }
    var changing by remember { mutableStateOf(false) }
    val change: (AgentSettings) -> Unit = { choice ->
        changing = true
        scope.launch {
            try {
                model.sessions.act(
                    "session.agent",
                    session,
                    fields("change" to RuntimeJson.encodeToJsonElement(AgentSettings.serializer(), choice))
                )
                failure = null
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (error: Exception) {
                failure = error.localizedMessage ?: model.words.didNotWork
            } finally {
                changing = false
            }
        }
    }

    @Composable
    fun shown(value: String, waits: Boolean): String =
        if (waits) stringResource(R.string.agent_after_turn, value) else value

    ListLine(agentLabel(session.agent), leading = { AgentMark(session.agent, 24.dp, account = session.programAccount) })
    if (readsModels && (models == null || loaded.asking) && loaded.failure == null) {
        ProgressCaption(stringResource(R.string.loading))
    }
    if (live.model && models != null && (models.isNotEmpty() || !loaded.listed)) {
        val currentLabel = models.firstOrNull { it.id == current.model }?.label ?: current.model
            ?: stringResource(R.string.default_value)
        MenuPicker(
            stringResource(R.string.model),
            shown(currentLabel, pending.model != null),
            models.map { it.id to it.label }.ifEmpty { listOf((current.model ?: "") to currentLabel) },
            leading = { AppIcon(AppSymbol.SPARKLE) },
            enabled = !changing && session.canControl,
            onOpen = loaded.ask.takeIf { !loaded.listed }
        ) { if (it.isNotEmpty() && it != current.model) change(AgentSettings(model = it)) }
    }
    val levels = loaded.levels(current.model)
    if (live.effort && levels.isNotEmpty()) {
        MenuPicker(
            stringResource(R.string.effort),
            shown(
                current.effort?.let { effortLabel(it) } ?: stringResource(R.string.default_value),
                pending.effort != null
            ),
            levels.map { it to effortLabel(it) },
            leading = { AppIcon(AppSymbol.GAUGE) },
            enabled = !changing && session.canControl
        ) { if (it != current.effort) change(AgentSettings(effort = it)) }
    }
    if (live.context && contexts.size > 1) {
        val window = contexts.firstOrNull { it.id == current.context }
        val costsMore = stringResource(R.string.context_window_costs_more)
        MenuPicker(
            stringResource(R.string.context_window),
            shown(window?.label ?: stringResource(R.string.default_value), pending.context != null),
            contexts.map { it.id to it.label },
            leading = { AppIcon(AppSymbol.CHIP) },
            enabled = !changing && session.canControl,
            subtitle = costsMore.takeIf { window?.costsMore == true },
            details = contexts.filter { it.costsMore }.associate { it.id to costsMore }
        ) { if (it != current.context) change(AgentSettings(context = it)) }
    }
    if (live.fast) {
        SwitchRow(
            shown(stringResource(R.string.agent_fast), pending.fast != null),
            current.fast ?: false,
            { change(AgentSettings(fast = it)) },
            leading = { AppIcon(AppSymbol.BOLT) },
            subtitle = stringResource(R.string.agent_fast_detail),
            enabled = !changing && session.canControl
        )
    }
    if (live.permissions.isNotEmpty()) {
        val options = AgentPermissions.entries.filter { it in live.permissions || it == current.permissions }
        MenuPicker(
            stringResource(R.string.agent_permissions),
            shown(current.permissions?.label() ?: stringResource(R.string.default_value), pending.permissions != null),
            options.map { it.name to it.label() },
            leading = { AppIcon((current.permissions ?: AgentPermissions.ASK).symbol) },
            enabled = !changing && session.canControl,
            details = options.associate { it.name to it.detail(session.agent) }
        ) {
            val permissions = AgentPermissions.valueOf(it)
            if (permissions != current.permissions) change(AgentSettings(permissions = permissions))
        }
    }
    if (live.keeps) {
        Text(
            stringResource(R.string.agent_keeps_settings, agentLabel(session.agent)),
            Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
            style = KodosiType.footnote,
            color = KodosiTheme.colors.inkMuted
        )
    }
    (failure ?: loaded.failure)?.let {
        Column(Modifier.padding(horizontal = 16.dp)) {
            ErrorNote(it)
            if (readsModels && models == null) {
                KodosiTextButton(onClick = loaded.retry) { Text(stringResource(R.string.try_again)) }
            }
        }
    }
}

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
    else -> id
}
