package com.kodosi.mobile.launcher

import com.kodosi.mobile.chat.UsageLimit
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.sessions.AgentKind
import kotlinx.coroutines.flow.update
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonObject

@Serializable
data class AgentAccount(
    val name: String,
    /** Its name as a person reads it. The engine says it. */
    val title: String = name,
    val identity: String? = null,
    val usage: PlanUsage? = null,
    /** Its plan was not read yet. */
    val usagePending: Boolean = false
) {
    val label: String get() = identity ?: name
}

@Serializable
data class PlanUsage(val limits: List<UsageLimit>)

@Serializable
data class AgentInfo(
    val agent: String,
    val installed: Boolean,
    val permissions: List<AgentPermissions>,
    val outputs: List<AgentOutput>,
    val defaultPermissions: AgentPermissions,
    val defaultOutput: AgentOutput,
    val accounts: List<AgentAccount> = emptyList(),
    /** More accounts can be added to it on its computer. */
    val addsAccounts: Boolean = false,
    val fast: Boolean = false,
    val chat: Boolean = false,
    val ownChat: Boolean = false,
    val dosi: Boolean = false,
    /** Null until it said so, and while no page asks. */
    val models: AgentModels? = null,
    /** It is asked for its models now. */
    val modelsPending: Boolean = false,
    /** Its versions, once the computer compared them. */
    val update: AgentUpdate? = null,
    val task: AgentTask? = null
) {
    val kind: AgentKind get() = AgentKind.of(agent)

    /** It is installed or updated now. */
    val setsUp: Boolean get() = task != null && task.failure == null

    val takesUpdate: Boolean get() = !setsUp && update?.updateAvailable == true && update.canUpdate
}

@Serializable
data class AgentUpdate(
    val installedVersion: String? = null,
    val latestVersion: String? = null,
    val updateAvailable: Boolean = false,
    val canUpdate: Boolean = false
)

/** An install or update of an agent. It runs as long as it has no failure. */
@Serializable
data class AgentTask(val kind: Kind, val failure: Failure? = null) {
    enum class Kind { INSTALL, UPDATE }

    /** [command] is what the person can run in a session to see more. */
    @Serializable
    data class Failure(val message: String, val command: String? = null)
}

/** How a person last started an agent on a computer. Null leaves the choice to the agent. */
@Serializable
data class AgentPick(
    val agent: String,
    val account: String? = null,
    val model: String? = null,
    val effort: String? = null,
    val context: String? = null,
    val permissions: AgentPermissions? = null,
    val output: AgentOutput? = null,
    val fast: Boolean = false,
    val chat: Boolean = true
) {
    val settings: AgentSettings get() = AgentSettings(model, effort, context, permissions, output, fast)

    /** An empty text takes a choice back. */
    internal fun with(change: AgentSettings): AgentPick = copy(
        model = (change.model ?: model)?.ifEmpty { null },
        effort = (change.effort ?: effort)?.ifEmpty { null },
        context = (change.context ?: context)?.ifEmpty { null },
        permissions = change.permissions ?: permissions,
        output = change.output ?: output,
        fast = change.fast ?: fast
    )

    fun fields(): JsonObject = fields(
        "agent" to agent,
        "account" to account,
        "model" to model,
        "effort" to effort,
        "context" to context,
        "permissions" to permissions,
        "output" to output,
        "fast" to fast,
        "chat" to chat
    )
}

/** What was last chosen on a computer: the agent, or the shell without one, and how each agent starts. */
@Serializable
data class AgentChoice(val agent: String? = null, val picks: List<AgentPick> = emptyList()) {
    fun pick(agent: String): AgentPick = picks.firstOrNull { it.agent == agent } ?: AgentPick(agent)

    fun with(changed: List<AgentPick>): AgentChoice =
        copy(picks = picks.filter { pick -> changed.none { it.agent == pick.agent } } + changed)
}

@Serializable
data class FolderList(
    val path: String,
    val home: String,
    val parent: String? = null,
    val folders: List<String> = emptyList(),
    val recent: List<String> = emptyList()
) {
    private val separator get() = if (home.contains('\\')) "\\" else "/"

    fun child(name: String): String = path.trimEnd('/', '\\') + separator + name

    fun shown(folder: String): String {
        val start = home.trimEnd('/', '\\') + separator
        return when {
            folder == home -> "~"
            folder.startsWith(start) -> "~" + separator + folder.removePrefix(start)
            else -> folder
        }
    }
}

data class LauncherState(
    /** What the computer can run. Null until it has said so. */
    private val shown: List<AgentInfo>? = null,
    val choice: AgentChoice = AgentChoice(),
    /** Only present while Dosi settings are open on this computer. */
    val dosi: AgentChoice? = null,
    val checkingUpdates: Boolean = false,
    val folders: FolderList? = null,
    /** Why nothing shows yet. */
    val failure: String? = null
) {
    val loaded: Boolean get() = shown != null

    val allAgents: List<AgentInfo> get() = shown.orEmpty()

    val agents: List<AgentInfo> get() = allAgents.filter { it.installed }

    /** The chosen agent. Null for the shell. */
    val agent: AgentInfo? get() = agents.firstOrNull { it.agent == choice.agent }

    val views: Set<Boolean> get() = agents.filter { it.chat }.map { choice.pick(it.agent).chat }.toSet()

    /** The last answer. The models that no page shows now do not come along. */
    internal fun with(answer: AgentsShown, keepsChoice: Boolean) = copy(
        shown = answer.agents.map { info ->
            info.copy(models = info.models ?: allAgents.firstOrNull { it.agent == info.agent }?.models)
        },
        choice = if (keepsChoice) choice else answer.choice,
        dosi = answer.dosi ?: dosi,
        checkingUpdates = answer.checksUpdates,
        failure = null
    )
}

@Serializable
internal data class AgentsShown(
    val revision: Long,
    val agents: List<AgentInfo>,
    val choice: AgentChoice,
    val checksUpdates: Boolean,
    val dosi: AgentChoice? = null
)
