package com.kodosi.mobile.projects

import com.kodosi.mobile.runtime.CommandSink
import com.kodosi.mobile.runtime.RuntimeEvent
import com.kodosi.mobile.runtime.RuntimeFailure
import com.kodosi.mobile.runtime.UuidV7
import com.kodosi.mobile.runtime.clippedUtf8
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.runtime.value
import java.time.Instant
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonObject

class ProjectStore(private val commands: CommandSink, private val scope: CoroutineScope) {
    val state: StateFlow<ProjectsState>
        field = MutableStateFlow(ProjectsState())
    private val drafts = mutableMapOf<String, ProjectDraft>()
    private val seen = mutableMapOf<String, Long>()
    private var userId: String? = null
    private var generation = 0
    private var reading: String? = null

    fun reset(userId: String?) {
        generation++
        this.userId = userId
        state.value = ProjectsState()
        drafts.clear()
        seen.clear()
        reading = null
    }

    fun project(id: String): Project? =
        state.value.details[id]?.project ?: state.value.projects.firstOrNull { it.id == id }

    fun receive(event: RuntimeEvent) {
        when (event.type) {
            "projects.snapshot" -> {
                val projects = event.value<List<Project>>("projects")
                val truncated = event.bool("projectsTruncated") == true
                val present = projects.map { it.id }.toSet()
                state.update {
                    it.copy(
                        projects = projects,
                        invitations = event.value("invitations"),
                        loaded = true,
                        listsRead = it.listsRead + 1,
                        truncated = truncated || event.bool("invitationsTruncated") == true,
                        snapshots = if (truncated) it.snapshots else it.snapshots.filterKeys(present::contains),
                        details = if (truncated) it.details else it.details.filterKeys(present::contains),
                        unread = it.unread.intersect(present)
                    )
                }
            }

            "project.snapshot", "project.result" -> if (event["content"] is JsonObject) apply(event.value("content"))
        }
    }

    private fun apply(next: ProjectSnapshot) {
        val draft = drafts[next.projectId]
        draft?.pending?.let { post ->
            if (next.messages.any { it.id == post.id && it.isOwn(userId) }) draft.finish(post.id)
        }
        state.update { current ->
            val previous = current.snapshots[next.projectId]
            val fresh = previous != null && next.messages.any {
                it.position > (previous.messages.maxOfOrNull { message -> message.position } ?: 0) &&
                    !it.deleted && !it.isOwn(userId)
            }
            val cleared = previous != null && next.clearedPosition > previous.clearedPosition
            current.copy(
                snapshots = current.snapshots + (next.projectId to (previous?.let(next::merging) ?: next)),
                unread = when {
                    fresh && reading != next.projectId -> current.unread + next.projectId
                    cleared -> current.unread - next.projectId
                    else -> current.unread
                }
            )
        }
    }

    fun refresh() = commands.perform("project.list")

    suspend fun open(id: String) {
        val epoch = generation
        val reply = commands.request("project.open", fields("projectId" to id))
        if (generation != epoch) return
        state.update {
            it.copy(
                details =
                    it.details + (id to ProjectDetail(reply.value("project"), reply.value("members")))
            )
        }
    }

    suspend fun read(id: String, before: Long? = null) {
        act(id, if (before == null) fields("type" to "read") else fields("type" to "read", "before" to before))
    }

    fun startReading(id: String) {
        reading = id
        see(id, looking = true)
    }

    fun keepReading(id: String) {
        if (reading == id) see(id, looking = false)
    }

    fun stopReading(id: String) {
        if (reading == id) reading = null
    }

    private fun see(id: String, looking: Boolean) {
        state.update { it.copy(unread = it.unread - id) }
        val position = state.value.snapshots[id]?.messages?.maxOfOrNull { it.position } ?: 0
        val sent = seen[id] ?: 0
        val unreadLook = looking && state.value.projects.any { it.id == id && it.unread }
        if (position <= sent && !unreadLook) return
        val read = maxOf(position, sent)
        seen[id] = read
        commands.perform("project.seen", fields("projectId" to id, "position" to read, "looking" to looking))
    }

    fun markUnread(id: String, unread: Boolean) {
        if (!unread) state.update { it.copy(unread = it.unread - id) }
        commands.perform("project.unread", fields("projectId" to id, "unread" to unread))
    }

    suspend fun act(id: String, action: JsonObject): RuntimeEvent =
        commands.request("project.act", fields("projectId" to id, "action" to action))

    suspend fun delete(id: String, message: ProjectMessage) {
        act(id, fields("type" to "deleteMessage", "messageId" to message.id))
    }

    suspend fun clearChat(id: String) {
        act(id, fields("type" to "clearConversation"))
    }

    internal fun draft(id: String, text: String = "", unconfirmed: String? = null): ProjectDraft =
        drafts.getOrPut(id) { ProjectDraft(text, unconfirmed) }

    fun post(id: String) {
        val author = userId ?: return
        val draft = draft(id)
        val text = draft.words.text.toString().trim()
        if (text.isEmpty() || draft.submitted != null) return
        val request = UuidV7.generate()
        val name = state.value.details[id]?.members?.firstOrNull { it.userId == author }?.name ?: author
        draft.begin(ProjectMessage(request, 0, author, name, text = text, createdAt = Instant.now().toString()))
        scope.launch(start = CoroutineStart.UNDISPATCHED) {
            try {
                commands.request(
                    "project.act",
                    fields(
                        "requestId" to request,
                        "projectId" to id,
                        "action" to fields("type" to "post", "text" to text)
                    )
                )
                draft.finish(request)
            } catch (error: RuntimeFailure) {
                draft.finish(request, error.localizedMessage.orEmpty())
            }
        }
    }

    suspend fun create(name: String): String {
        val id = UuidV7.generate()
        commands.request("project.create", fields("requestId" to id, "name" to name.trim()))
        return id
    }

    suspend fun respond(invitation: ProjectInvitation, accept: Boolean) {
        commands.request(
            if (accept) "project.invitation.accept" else "project.invitation.reject",
            fields("invitationId" to invitation.id)
        )
    }

    suspend fun createTask(
        id: String,
        title: String,
        description: String,
        repositories: Set<String>,
        issueRepository: String? = null
    ) {
        val action = fields(
            "type" to "createTask",
            "title" to title.trim().clippedUtf8(256),
            "description" to description.trim().clippedUtf8(16384),
            "repositoryIds" to repositories.sorted()
        )
        act(
            id,
            if (issueRepository ==
                null
            ) {
                action
            } else {
                JsonObject(action + fields("issueRepositoryId" to issueRepository))
            }
        )
    }

    suspend fun updateTask(id: String, task: ProjectTask, change: String, note: String? = null) {
        val action = fields("type" to "updateTask", "taskId" to task.id, "change" to change)
        act(id, if (note.isNullOrBlank()) action else JsonObject(action + fields("note" to note.trim())))
    }

    suspend fun addRepository(id: String, address: String) {
        act(id, fields("type" to "addRepository", "url" to address.trim()))
    }

    suspend fun issues(id: String, repository: String): List<ProjectIssue> =
        act(id, fields("type" to "issues", "repositoryId" to repository)).value("issues")

    suspend fun importIssue(id: String, issue: ProjectIssue) {
        act(id, fields("type" to "importIssue", "repositoryId" to issue.repositoryId, "number" to issue.number))
    }
}
