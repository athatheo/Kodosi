package com.kodosi.mobile.sessions

import com.kodosi.mobile.runtime.CommandSink
import com.kodosi.mobile.runtime.InvalidEvent
import com.kodosi.mobile.runtime.RuntimeEvent
import com.kodosi.mobile.runtime.RuntimeFailure
import com.kodosi.mobile.runtime.RuntimeJson
import com.kodosi.mobile.runtime.UuidV7
import com.kodosi.mobile.runtime.fields
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonPrimitive

data class SessionsState(
    val sessions: List<RuntimeSession> = emptyList(),
    val loaded: Boolean = false,
    val listed: Boolean = false
)

data class OpenResult(val failure: String?)

class SessionStore(private val commands: CommandSink) {
    val state: StateFlow<SessionsState>
        field = MutableStateFlow(SessionsState())

    val openResults: StateFlow<Map<String, OpenResult>>
        field = MutableStateFlow(emptyMap())

    private val opening = HashMap<String, Any>()
    private var listing: String? = null
    private var watching: String? = null

    fun session(id: String): RuntimeSession? = state.value.sessions.firstOrNull { it.id == id }

    fun notificationTarget(id: String): RuntimeSession? {
        val listed = state.value.sessions.filterNot { it.hidden }
        return listed.firstOrNull { it.id == id } ?: listed.firstOrNull { it.restoredFrom == id && it.isOwner }
    }

    fun reset() {
        state.value = SessionsState()
        openResults.value = emptyMap()
        opening.clear()
        listing = null
        watching = null
    }

    fun receive(event: RuntimeEvent) {
        when (event.type) {
            "sessions.snapshot" -> receiveSnapshot(event)
            "session.result" -> settleList(event)
        }
    }

    // Track requestId so UI waits for session.result before treating an empty list as loaded.
    fun list() {
        val request = UuidV7.generate()
        listing = request
        commands.perform("session.list", mapOf("requestId" to JsonPrimitive(request)))
    }

    fun absorb(event: RuntimeEvent) = settleList(event)

    fun watch(sessionId: String, shown: Boolean) {
        val next = if (shown) sessionId else watching.takeIf { it != sessionId }
        if (next == watching) return
        watching = next
        reportVisible()
    }

    /**
     * Tells the runtime what the app shows, also when the runtime starts again. The app is on the
     * screen while it is in front, and `app.lifecycle` tells the runtime when it is not.
     */
    fun reportVisible() {
        val visible = watching?.let { listOf(JsonPrimitive(it)) }.orEmpty()
        commands.perform(
            "session.visible",
            mapOf(
                "sessionIds" to JsonArray(visible),
                "watching" to JsonPrimitive(watching != null),
                "onScreen" to JsonPrimitive(true)
            )
        )
    }

    // Record a result in finally even on cancellation so the screen does not stay stuck on
    // "Connecting" waiting for a reply nobody is observing.
    suspend fun open(sessionId: String): OpenResult {
        val attempt = Any()
        opening[sessionId] = attempt
        openResults.update { it - sessionId }
        var result = OpenResult(failure = null)
        try {
            commands.request("session.openRemote", mapOf("sessionId" to JsonPrimitive(sessionId)))
        } catch (failure: RuntimeFailure) {
            result = OpenResult(failure.message.orEmpty())
        } finally {
            if (opening[sessionId] === attempt) {
                opening.remove(sessionId)
                openResults.update { it + (sessionId to result) }
            }
        }
        return result
    }

    fun pick(face: SessionFace, sessionId: String) {
        commands.perform(
            "session.face",
            mapOf(
                "sessionId" to JsonPrimitive(sessionId),
                "face" to RuntimeJson.encodeToJsonElement(SessionFace.serializer(), face)
            )
        )
    }

    fun markUnread(sessionId: String, unread: Boolean) {
        commands.perform("session.unread", fields("sessionId" to sessionId, "unread" to unread))
    }

    fun disconnect(sessionId: String) {
        opening.remove(sessionId)
        openResults.update { it - sessionId }
        commands.perform("session.disconnect", mapOf("sessionId" to JsonPrimitive(sessionId)))
    }

    suspend fun act(
        operation: String,
        session: RuntimeSession,
        extra: Map<String, kotlinx.serialization.json.JsonElement> = emptyMap()
    ) = commands.request(
        operation,
        fields("sessionId" to session.id, "expectedRuntimeIncarnationId" to session.incarnationId) + extra
    )

    private fun receiveSnapshot(event: RuntimeEvent) {
        val sessions = event["sessions"] ?: throw InvalidEvent("a terminal list has no terminals")
        val received = RuntimeJson.decodeFromJsonElement(ListSerializer(RuntimeSession.serializer()), sessions)
        if (received.distinctBy { it.id }.size !=
            received.size
        ) {
            throw InvalidEvent("a terminal list repeats a terminal")
        }
        state.update { it.copy(sessions = received, loaded = true) }
    }

    private fun settleList(event: RuntimeEvent) {
        if (listing == null || event.string("requestId") != listing) return
        listing = null
        state.update { it.copy(listed = true) }
    }
}
