package com.kodosi.mobile.launcher

import com.kodosi.mobile.runtime.CommandSink
import com.kodosi.mobile.runtime.RuntimeEvent
import com.kodosi.mobile.runtime.failureOf
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.runtime.quietly
import com.kodosi.mobile.runtime.string
import com.kodosi.mobile.runtime.value
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonObject

/**
 * The agents of one computer: which there are, how the next session starts, what they offer and used of their plans,
 * and their installs. That computer keeps all of it. The app says what its pages show, and draws the last answer.
 */
class Launcher(private val commands: CommandSink, private val scope: CoroutineScope, val computer: String) {
    val state: StateFlow<LauncherState>
        field = MutableStateFlow(LauncherState())

    /** What a page shows beside the computer's list of agents. */
    private class Look(val models: String?, val plan: String?, val updates: Boolean, val dosi: Boolean)

    private val looks = mutableListOf<Look>()
    private var following: Job? = null

    /** The choices that are on their way. What the person chose stands until the computer has them all. */
    private var choosing = 0

    private suspend fun request(operation: String, vararg extra: Pair<String, Any?>): RuntimeEvent =
        commands.request(operation, fields("computer" to computer, *extra))

    /** Keeps what a page shows up to date for as long as this runs. */
    suspend fun look(models: String? = null, plan: String? = null, updates: Boolean = false, dosi: Boolean = false) {
        val look = Look(models, plan, updates, dosi)
        looks += look
        followLooks()
        try {
            awaitCancellation()
        } finally {
            looks -= look
            val leftDosi = dosi && looks.none { it.dosi }
            if (leftDosi) state.update { it.copy(dosi = null) }
            if (looks.isEmpty() || leftDosi) followLooks()
        }
    }

    private fun followLooks() {
        following?.cancel()
        following = if (looks.isEmpty()) null else scope.launch { follow() }
    }

    /** The first answer comes at once, each later one with something new. */
    private suspend fun follow() {
        var seen: Long? = null
        while (true) {
            val dosi = looks.any { it.dosi }
            val wanted = fields(
                "models" to looks.mapNotNull { it.models }.distinct(),
                "plans" to looks.mapNotNull { it.plan }.distinct(),
                "updates" to looks.any { it.updates },
                "dosi" to dosi
            )
            var answered = false
            val failure = failureOf("") {
                seen = read(wanted, seen) ?: seen
                answered = true
            }
            if (answered) continue
            seen = null
            state.update { if (it.loaded && !dosi) it else it.copy(failure = failure, dosi = null) }
            delay(2.seconds)
        }
    }

    /** Answers which revision it was, or null when there was nothing new. */
    private suspend fun read(look: JsonObject, after: Long? = null): Long? {
        val answer =
            request("agents.read", "look" to look, "after" to after).value<AgentsShown?>("agents") ?: return null
        state.update { it.with(answer, keepsChoice = choosing > 0) }
        return answer.revision
    }

    /** Asks an agent for its models that says them only on request, because it can open its own sign-in there. */
    suspend fun askModels(agent: String) = quietly { read(fields("models" to listOf(agent), "asked" to true)) }

    suspend fun checkUpdates() = quietly { read(fields("updates" to true, "asked" to true)) }

    /** Installs or updates an agent. The state says how it goes. */
    suspend fun setUp(agent: String, kind: AgentTask.Kind) {
        request("agents.${kind.name.lowercase()}", "agent" to agent)
    }

    /** Shows a choice at once, and keeps it on the computer. */
    private suspend fun choose(change: JsonObject, chosen: (AgentChoice) -> AgentChoice) {
        state.update { it.copy(choice = chosen(it.choice)) }
        choosing++
        try {
            val settled = request("agents.choose", "change" to change).value<AgentChoice>("choice")
            if (choosing == 1) state.update { it.copy(choice = settled) }
        } finally {
            choosing--
        }
    }

    private fun tab(agent: String?) = fields("type" to "tab", "agent" to agent)

    private fun AgentPick.change() = JsonObject(fields() + fields("type" to "pick"))

    suspend fun chooseAgent(agent: String?) = choose(tab(agent)) { it.copy(agent = agent) }

    suspend fun choose(pick: AgentPick) = choose(pick.change()) { it.with(listOf(pick)) }

    /** Only the computer's observed choices update Dosi, including changes made on another device. */
    suspend fun chooseForDosi(agent: String) {
        request("dosi.setup", "change" to tab(agent))
    }

    suspend fun chooseForDosi(pick: AgentPick) {
        request("dosi.setup", "change" to pick.change())
    }

    suspend fun chooseView(chat: Boolean) = choose(fields("type" to "view", "chat" to chat)) { choice ->
        choice.with(state.value.agents.filter { it.chat }.map { choice.pick(it.agent).copy(chat = chat) })
    }

    suspend fun folders(path: String? = null): FolderList {
        val folders = request("folders.list", "path" to path).value<FolderList>("folders")
        if (path == null) state.update { it.copy(folders = folders) }
        return folders
    }

    suspend fun projectFolder(project: String): String? =
        request("folders.project", "projectId" to project).string("path")

    suspend fun setProjectFolder(project: String, path: String?) {
        request("folders.project", "projectId" to project, "path" to path, "clear" to (path == null))
    }

    suspend fun run(command: String): String? = request("session.create", "command" to command).string("sessionId")

    /** Starts [agent], or the shell without one, as the person chose it. */
    suspend fun start(
        agent: AgentInfo?,
        directory: String?,
        prompt: String?,
        project: String?,
        chatOnly: Boolean
    ): String? {
        val pick = agent?.let { state.value.choice.pick(it.agent) }
        // A provider can defer listing its models. Empty IDs would clear the saved selection.
        val plan = pick?.copy(
            model = pick.model.orEmpty(),
            effort = pick.effort.orEmpty(),
            context = pick.context.orEmpty(),
            output = pick.output.takeIf { agent.outputs.isNotEmpty() },
            chat = agent.chat && (chatOnly || pick.chat)
        )
        return request(
            "session.create",
            "workingDir" to directory,
            "projectId" to project,
            "agent" to plan?.fields(),
            "prompt" to prompt?.trim()?.takeIf { it.isNotEmpty() }
        ).string("sessionId")
    }
}
