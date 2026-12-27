package com.kodosi.mobile.projects

import com.kodosi.mobile.chat.draft.DraftPlace
import com.kodosi.mobile.chat.draft.UnsentWords
import com.kodosi.mobile.runtime.CommandSink
import com.kodosi.mobile.runtime.RuntimeEvent
import com.kodosi.mobile.runtime.RuntimeFailure
import com.kodosi.mobile.runtime.UuidV7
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
    // An answer belongs to the membership that asked, even if the person later rejoins.
    private class Membership {
        /** A history reset can move the first message while an earlier page is in flight. */
        var readingBefore: Long? = null
    }

    val state: StateFlow<ProjectsState>
        field = MutableStateFlow(ProjectsState())
    private val drafts = mutableMapOf<String, ProjectDraft>()
    private val memberships = mutableMapOf<String, Membership>()
    private var userId: String? = null

    fun reset(userId: String?) {
        this.userId = userId
        state.value = ProjectsState()
        drafts.values.forEach { it.unsent.close() }
        drafts.clear()
        memberships.clear()
    }

    fun receive(event: RuntimeEvent) {
        when (event.type) {
            "projects.snapshot" -> {
                val projects = event.value<List<Project>>("projects")
                val invitations = event.value<List<ProjectInvitation>>("invitations")
                val removed = memberships.keys.retainAll(projects.map { it.id }.toSet())
                for (project in projects) {
                    if (project.id !in memberships) memberships[project.id] = Membership()
                }
                state.update {
                    val retained = if (removed) it.keepMemberships() else it
                    retained.copy(projects = projects, invitations = invitations, loaded = true)
                }
            }

            "projects.news" -> {
                val news = event.value<List<ProjectNews>>("news").associateBy { it.id }
                state.update { known ->
                    known.copy(
                        projects = known.projects.map { project ->
                            news[project.id]?.let { project.copy(unread = it.unread, newMessages = it.newMessages) }
                                ?: project
                        }
                    )
                }
            }

            "project.snapshot" -> take(event.value("content"))

            "project.earlier" -> {
                val earlier = event.value<ProjectSnapshot>("content")
                val before = memberships[earlier.projectId]?.readingBefore ?: return
                if (state.value.snapshots[earlier.projectId]?.messages?.firstOrNull()?.position == before) take(earlier)
            }

            else -> event.untaken()
        }
    }

    private fun ProjectsState.keepMemberships() = copy(snapshots = snapshots.filterKeys(memberships::containsKey))

    private fun membership(id: String): Membership? {
        if (state.value.loaded) return memberships[id]
        return memberships.getOrPut(id) { Membership() }
    }

    private fun take(news: ProjectSnapshot) {
        val id = news.projectId
        if (id !in memberships) {
            if (state.value.loaded) return
            memberships[id] = Membership()
        }
        val draft = drafts[id]
        draft?.pending?.let { post ->
            if (news.messages.any { it.id == post.id && it.isOwn(userId) }) draft.finish(post.id)
        }
        state.update { it.copy(snapshots = it.snapshots + (id to (it.snapshots[id]?.with(news) ?: news))) }
    }

    suspend fun refresh() {
        commands.request("project.list")
    }

    suspend fun read(id: String, before: Long? = null) {
        val membership = membership(id) ?: return
        if (before == null) {
            act(id, fields("type" to "read"))
            return
        }
        if (membership.readingBefore != null) return
        membership.readingBefore = before
        try {
            act(id, fields("type" to "read", "before" to before))
        } finally {
            membership.readingBefore = null
        }
    }

    fun markUnread(id: String, unread: Boolean) {
        commands.perform("project.unread", fields("projectId" to id, "unread" to unread))
    }

    private suspend fun act(id: String, action: JsonObject, request: String = UuidV7.generate()): RuntimeEvent =
        commands.request("project.act", fields("requestId" to request, "projectId" to id, "action" to action))

    suspend fun delete(id: String, message: ProjectMessage) {
        act(id, fields("type" to "deleteMessage", "messageId" to message.id))
    }

    suspend fun clearChat(id: String) {
        act(id, fields("type" to "clearConversation"))
    }

    internal fun draft(id: String): ProjectDraft = drafts.getOrPut(id) { ProjectDraft(UnsentWords(commands, scope)) }
        .also { it.unsent.open(DraftPlace.project(id)) }

    fun post(id: String) {
        val author = userId ?: return
        val draft = draft(id)
        if (draft.pending != null || draft.words.text.isBlank()) return
        val message = draft.unsent.now()
        val text = message.text.trim()
        val request = UuidV7.generate()
        val name = state.value.project(id)?.members?.firstOrNull { it.userId == author }?.name ?: author
        draft.begin(ProjectMessage(request, 0, author, name, text = text, createdAt = Instant.now().toString()))
        scope.launch(start = CoroutineStart.UNDISPATCHED) {
            try {
                act(id, fields("type" to "post", "text" to text, "drafted" to true), request)
                draft.finish(request)
            } catch (error: RuntimeFailure) {
                draft.fail(request, message, error.localizedMessage.orEmpty())
            }
        }
        // It shows in the chat now. The engine keeps it until it is in the project.
        draft.unsent.sent(message)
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

    suspend fun invite(id: String, user: String) {
        commands.request("project.invite", fields("projectId" to id, "userId" to user))
    }

    suspend fun removeMember(id: String, user: String) {
        commands.request("project.removeMember", fields("projectId" to id, "userId" to user))
    }

    suspend fun rename(id: String, name: String) {
        commands.request("project.rename", fields("projectId" to id, "name" to name.trim()))
    }

    suspend fun leave(id: String, delete: Boolean) {
        commands.request(if (delete) "project.delete" else "project.leave", fields("projectId" to id))
        if (memberships.remove(id) != null) state.update { it.keepMemberships() }
    }

    suspend fun createTask(id: String, message: ProjectMessage) {
        act(id, fields("type" to "taskFromMessage", "position" to message.position))
    }

    suspend fun createTask(id: String, title: String, description: String, repositories: Set<String>) {
        act(
            id,
            fields(
                "type" to "createTask",
                "title" to title.trim(),
                "description" to description.trim(),
                "repositoryIds" to repositories.sorted()
            )
        )
    }

    suspend fun updateTask(id: String, task: ProjectTask, change: String, note: String? = null) {
        val action = fields("type" to "updateTask", "taskId" to task.id, "change" to change)
        act(id, if (note.isNullOrBlank()) action else JsonObject(action + fields("note" to note.trim())))
    }

    suspend fun addRepository(id: String, address: String) {
        act(id, fields("type" to "addRepository", "url" to address.trim()))
    }
}
