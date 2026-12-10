package com.kodosi.mobile.sessions

import com.kodosi.mobile.runtime.CommandSink
import com.kodosi.mobile.runtime.RuntimeJson
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.runtime.flag
import com.kodosi.mobile.runtime.objects
import com.kodosi.mobile.runtime.string
import com.kodosi.mobile.runtime.value
import kotlin.time.Duration.Companion.seconds
import kotlin.time.TimeMark
import kotlin.time.TimeSource
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.isActive
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonObject

@Serializable
data class AgentAccount(val name: String, val identity: String? = null)

@Serializable
data class AgentInfo(
    val agent: String,
    val installed: Boolean,
    val permissions: List<AgentPermissions>,
    val outputs: List<AgentOutput>,
    val defaultPermissions: AgentPermissions,
    val defaultOutput: AgentOutput,
    val accounts: List<AgentAccount> = emptyList(),
    val reportsUsage: Boolean = false,
    val fast: Boolean = false,
    val chat: Boolean = false,
    val ownChat: Boolean = false
)

@Serializable
data class ModelContext(val id: String, val label: String, val costsMore: Boolean = false)

@Serializable
data class AgentModel(
    val id: String,
    val label: String,
    val efforts: List<String> = emptyList(),
    val contexts: List<ModelContext> = emptyList()
)

fun List<AgentModel>.levels(model: String?, efforts: List<String>): List<String> {
    val chosen = firstOrNull { it.id == model } ?: return efforts
    return efforts.filter(chosen.efforts::contains)
}

fun List<AgentModel>.contexts(model: String?): List<ModelContext> = firstOrNull { it.id == model }?.contexts.orEmpty()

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
    val chat: Boolean = false
) {
    fun fields(): JsonObject = fields(
        "agent" to agent,
        "account" to account,
        "model" to model,
        "effort" to effort,
        "context" to context,
        "permissions" to permissions?.let { RuntimeJson.encodeToJsonElement(AgentPermissions.serializer(), it) },
        "output" to output?.let { RuntimeJson.encodeToJsonElement(AgentOutput.serializer(), it) },
        "fast" to fast,
        "chat" to chat
    )
}

@Serializable
private data class AgentChoice(val agent: String?, val picks: List<AgentPick>, val viewChosen: Boolean = false)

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

    fun name(folder: String): String = if (folder == home) "~" else lastName(folder)
}

@Serializable
data class AgentUpdateInfo(
    val agent: String,
    val installedVersion: String? = null,
    val latestVersion: String? = null,
    val updateAvailable: Boolean = false,
    val canUpdate: Boolean = false
)

@Serializable
data class AgentUpdatesReply(val agents: List<AgentUpdateInfo> = emptyList())

@Serializable
data class AgentTask(
    val agent: String,
    val kind: String,
    val status: String,
    val message: String? = null,
    val command: String? = null
)

@Serializable
data class AgentTasksReply(val revision: Long = 0, val tasks: List<AgentTask> = emptyList())

data class LauncherState(
    val loaded: Boolean = false,
    val agents: List<AgentInfo> = emptyList(),
    val allAgents: List<AgentInfo> = emptyList(),
    val agent: String? = null,
    val picks: List<AgentPick> = emptyList(),
    val viewChosen: Boolean = false,
    val models: List<AgentModel> = emptyList(),
    val modelsLoaded: Boolean = false,
    val modelsListed: Boolean = false,
    val askingModels: String? = null,
    val efforts: List<String> = emptyList(),
    val folders: FolderList? = null,
    val usage: List<JsonObject> = emptyList(),
    val usageRead: Boolean = false,
    val readingUsage: Boolean = false,
    val updates: Map<String, AgentUpdateInfo> = emptyMap(),
    val updatesChecked: Boolean = false,
    val checkingUpdates: Boolean = false,
    val tasks: Map<String, AgentTask> = emptyMap()
) {
    val loadingUsage: Boolean get() = readingUsage && !usageRead

    val updatableAgents: List<AgentInfo>
        get() = agents.filter { info ->
            tasks[info.agent]?.status != "running" &&
                updates[info.agent]?.updateAvailable == true &&
                updates[info.agent]?.canUpdate == true
        }

    val pick: AgentPick? get() = picks.firstOrNull { it.agent == agent }

    /** The views that the agents with a chat open in, none until the person chose them, when a start still asks. */
    val views: Set<Boolean>
        get() = if (viewChosen) {
            agents.filter { it.chat }.map { info -> picks.firstOrNull { it.agent == info.agent }?.chat == true }.toSet()
        } else {
            emptySet()
        }

    val levels: List<String> get() = models.levels(pick?.model, efforts)

    val contexts: List<ModelContext> get() = models.contexts(pick?.model)

    val contextId: String? get() = pick?.context?.takeIf { id -> contexts.any { it.id == id } }

    val asksForView: Boolean get() = !viewChosen && agents.any { it.agent == agent && it.chat }
}

class Launcher(private val commands: CommandSink, val computer: String) {
    val state: StateFlow<LauncherState>
        field = MutableStateFlow(LauncherState())
    private var changes = 0
    private var listed: TimeMark? = null
    private var checksUpdatesAgain = false
    private var checksUpdatesForce = false
    private var serverTasks: Map<String, AgentTask> = emptyMap()
    private var localTaskErrors: Map<String, AgentTask> = emptyMap()
    private var tasksRevision: Long? = null

    suspend fun refresh() {
        list()
        models(state.value.agent)
    }

    suspend fun agents(force: Boolean = false) {
        if (force || listed?.let { it.elapsedNow() < RELISTING } != true) list()
    }

    private suspend fun list() {
        val asOf = changes
        val result = commands.request("provider.agents", fields("computer" to computer)).value<JsonObject>("result")
        val allAgents = result.objects("agents").map {
            RuntimeJson.decodeFromJsonElement(AgentInfo.serializer(), it)
        }
        val agents = allAgents.filter { it.installed }
        state.update { it.copy(loaded = true, agents = agents, allAgents = allAgents) }
        val choice = RuntimeJson.decodeFromJsonElement(AgentChoice.serializer(), result.getValue("choice"))
        if (changes == asOf) {
            state.update { it.copy(agent = choice.agent?.takeIf { id -> agents.any { it.agent == id } }) }
            adopt(choice, asOf)
        }
        listed = TimeSource.Monotonic.markNow()
    }

    suspend fun models(agent: String?, ask: Boolean = false) {
        if (ask && state.value.askingModels == agent) return
        if (!ask) {
            state.update {
                it.copy(models = emptyList(), efforts = emptyList(), modelsLoaded = agent == null, modelsListed = false)
            }
        }
        if (agent == null) return
        if (ask) state.update { it.copy(askingModels = agent) }
        try {
            val asOf = changes
            val result = commands.request(
                "provider.agentModels",
                fields("computer" to computer, "agent" to agent, "ask" to ask)
            ).value<JsonObject>("result")
            if (state.value.agent != agent) return
            val listed = result.flag("listed")
            if (!listed && (ask || state.value.modelsListed)) return
            adopt(RuntimeJson.decodeFromJsonElement(AgentChoice.serializer(), result.getValue("choice")), asOf)
            state.update {
                it.copy(
                    modelsLoaded = true,
                    modelsListed = listed,
                    models = result.objects("models").map { entry ->
                        RuntimeJson.decodeFromJsonElement(AgentModel.serializer(), entry)
                    },
                    efforts = result.objects("efforts").mapNotNull { option -> option.string("id") }
                )
            }
        } finally {
            if (ask) state.update { if (it.askingModels == agent) it.copy(askingModels = null) else it }
        }
    }

    suspend fun chooseAgent(agent: String?) {
        val asOf = ++changes
        state.update {
            it.copy(
                agent = agent,
                models = emptyList(),
                efforts = emptyList(),
                modelsLoaded = agent == null
            )
        }
        val choice = commands.request(
            "provider.choose",
            fields(
                "computer" to computer,
                "change" to fields("type" to "tab", "agent" to agent)
            )
        ).value<AgentChoice>("result")
        adopt(choice, asOf)
        if (asOf != changes) return
        models(agent)
    }

    suspend fun choose(pick: AgentPick) {
        val asOf = ++changes
        state.update {
            val saved = it.picks.firstOrNull { saved -> saved.agent == pick.agent }
            it.copy(
                picks = it.picks.filter { saved -> saved.agent != pick.agent } + pick,
                viewChosen = it.viewChosen || pick.chat != (saved?.chat == true)
            )
        }
        val choice = commands.request(
            "provider.choose",
            fields(
                "computer" to computer,
                "change" to JsonObject(pick.fields() + fields("type" to "pick"))
            )
        ).value<AgentChoice>("result")
        adopt(choice, asOf)
    }

    suspend fun chooseView(chat: Boolean) {
        val asOf = ++changes
        state.update {
            val chats = it.agents.filter { info -> info.chat }.map { info -> info.agent }
            it.copy(
                picks = it.picks.filter { pick -> pick.agent !in chats } + chats.map { agent ->
                    (it.picks.firstOrNull { pick -> pick.agent == agent } ?: AgentPick(agent)).copy(chat = chat)
                },
                viewChosen = true
            )
        }
        val choice = commands.request(
            "provider.choose",
            fields(
                "computer" to computer,
                "change" to fields("type" to "view", "chat" to chat)
            )
        ).value<AgentChoice>("result")
        adopt(choice, asOf)
    }

    private fun adopt(choice: AgentChoice, asOf: Int) {
        if (asOf != changes) return
        state.update { it.copy(picks = choice.picks, viewChosen = choice.viewChosen) }
    }

    suspend fun folders(path: String? = null): FolderList {
        val fields = fields("computer" to computer)
        val reply = commands.request("folders.list", if (path == null) fields else fields + fields("path" to path))
        return reply.value<FolderList>("folders").also { folders -> state.update { it.copy(folders = folders) } }
    }

    suspend fun usage() {
        state.update { it.copy(readingUsage = true) }
        try {
            val result = commands.request("provider.usage", fields("computer" to computer)).value<JsonObject>("result")
            state.update { it.copy(usage = result.objects("accounts"), usageRead = true) }
        } finally {
            state.update { it.copy(readingUsage = false) }
        }
    }

    suspend fun checkUpdates(force: Boolean = false) {
        if (state.value.checkingUpdates) {
            checksUpdatesAgain = true
            checksUpdatesForce = checksUpdatesForce || force
            return
        }
        state.update { it.copy(checkingUpdates = true) }
        var runForce = force
        try {
            do {
                checksUpdatesAgain = false
                checksUpdatesForce = false
                try {
                    val reply = commands.request(
                        "provider.agentUpdates",
                        fields("computer" to computer, "force" to runForce)
                    ).value<AgentUpdatesReply>("result")
                    state.update {
                        it.copy(
                            updates = reply.agents.associateBy { info -> info.agent },
                            updatesChecked = true
                        )
                    }
                    if (runForce) {
                        try {
                            agents(force = true)
                        } catch (cancelled: CancellationException) {
                            throw cancelled
                        } catch (_: Exception) {
                        }
                    }
                } catch (cancelled: CancellationException) {
                    throw cancelled
                } catch (_: Exception) {
                }
                runForce = checksUpdatesForce
            } while (checksUpdatesAgain && currentCoroutineContext().isActive)
        } finally {
            state.update { it.copy(checkingUpdates = false) }
        }
    }

    suspend fun installAgent(agent: String) {
        localTaskErrors = localTaskErrors - agent
        rebuildTasks()
        try {
            val reply = commands.request(
                "provider.installAgent",
                fields("computer" to computer, "agent" to agent)
            ).value<AgentTasksReply>("result")
            if (adoptTasks(reply)) {
                refreshAfterTask()
            }
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (error: Exception) {
            localTaskErrors = localTaskErrors + (agent to AgentTask(agent, "install", "failed", error.localizedMessage))
            rebuildTasks()
        }
    }

    suspend fun updateAgent(agent: String) {
        localTaskErrors = localTaskErrors - agent
        rebuildTasks()
        try {
            val reply = commands.request(
                "provider.updateAgent",
                fields("computer" to computer, "agent" to agent)
            ).value<AgentTasksReply>("result")
            if (adoptTasks(reply)) {
                refreshAfterTask()
            }
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (error: Exception) {
            localTaskErrors = localTaskErrors + (agent to AgentTask(agent, "update", "failed", error.localizedMessage))
            rebuildTasks()
        }
    }

    suspend fun updateAllAgents() {
        state.value.updatableAgents.forEach { info -> updateAgent(info.agent) }
    }

    suspend fun watchTasks() {
        var first = true
        while (currentCoroutineContext().isActive) {
            try {
                val base = fields("computer" to computer)
                val rev = tasksRevision
                val request = if (!first && rev != null) JsonObject(base + fields("after" to rev)) else base
                first = false
                val reply = commands.request("provider.agentTasks", request).value<AgentTasksReply>("result")
                if (adoptTasks(reply)) {
                    refreshAfterTask()
                }
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (_: Exception) {
                delay(2.seconds)
            }
        }
    }

    private suspend fun refreshAfterTask() {
        try {
            agents(force = true)
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (_: Exception) {
        }
        checkUpdates(force = true)
    }

    private fun adoptTasks(reply: AgentTasksReply): Boolean {
        val current = tasksRevision
        if (current != null && reply.revision < current && !(reply.revision == 0L && reply.tasks.isEmpty())) {
            return false
        }
        val previouslyRunning = serverTasks.values
            .filter { it.status == "running" }
            .map { it.agent }
            .toSet()
        val next = reply.tasks.associateBy { it.agent }
        val finished = previouslyRunning.any { agent -> next[agent]?.status == "done" }
        tasksRevision = reply.revision
        if (next != serverTasks) {
            val cleared = next.entries.filter { (agent, task) -> serverTasks[agent] != task }.map { it.key }
            if (cleared.isNotEmpty()) {
                localTaskErrors = localTaskErrors - cleared.toSet()
            }
            serverTasks = next
            rebuildTasks()
        }
        return finished
    }

    private fun rebuildTasks() {
        val merged = serverTasks + localTaskErrors.filter { (agent, _) ->
            serverTasks[agent]?.status != "running"
        }
        if (merged != state.value.tasks) {
            state.update { it.copy(tasks = merged) }
        }
    }

    suspend fun run(command: String): String? =
        commands.request("session.create", fields("computer" to computer, "command" to command)).string("sessionId")

    suspend fun start(directory: String?, prompt: String, project: String?, chat: Boolean? = null): String? {
        val current = state.value
        val agent = current.agents.firstOrNull { it.agent == current.agent }
        val pick = current.pick
        val account = agent?.accounts?.firstOrNull { it.name == pick?.account } ?: agent?.accounts?.firstOrNull()
        val model = pick?.model?.takeIf { value -> current.models.any { it.id == value } }
        val effort = pick?.effort?.takeIf(current.levels::contains)
        val plan = agent?.let {
            AgentPick(
                it.agent,
                account?.name,
                model ?: "",
                effort ?: "",
                current.contextId ?: "",
                pick?.permissions?.takeIf(it.permissions::contains) ?: it.defaultPermissions,
                if (it.outputs.isEmpty()) null else pick?.output?.takeIf(it.outputs::contains) ?: it.defaultOutput,
                it.fast && pick?.fast == true,
                it.chat && (chat ?: (pick?.chat == true))
            ).fields()
        }
        val words = prompt.replace('\n', ' ').replace('\r', ' ').replace('\t', ' ').trim()
        return commands.request(
            "session.create",
            fields(
                "computer" to computer,
                "workingDir" to directory,
                "projectId" to project,
                "agent" to plan,
                "prompt" to words.takeIf { agent != null && it.isNotEmpty() }
            )
        ).string("sessionId")
    }
}

private val RELISTING = 8.seconds
