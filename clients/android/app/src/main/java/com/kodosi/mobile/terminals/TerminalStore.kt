package com.kodosi.mobile.terminals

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
import kotlinx.serialization.Serializable
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonPrimitive

data class TerminalsState(
    val sessions: List<RuntimeSession> = emptyList(),
    val loaded: Boolean = false,
    val listed: Boolean = false
)

data class OpenResult(val failure: String?)

@Serializable
private data class SavedFace(val id: String, val pick: FacePick, val owner: String? = null, val host: String? = null)

class TerminalStore(
    private val commands: CommandSink,
    private val loadFaces: () -> String? = { null },
    private val saveFaces: (String) -> Unit = {}
) {
    val state: StateFlow<TerminalsState>
        field = MutableStateFlow(TerminalsState())

    val openResults: StateFlow<Map<String, OpenResult>>
        field = MutableStateFlow(emptyMap())

    val faces: StateFlow<Map<String, FacePick>>
        field = MutableStateFlow(emptyMap())
    private val opening = HashMap<String, Any>()
    private var listing: String? = null
    private var watching: String? = null
    private var savedFaces = emptyList<SavedFace>()

    init {
        restoreFaces()
    }

    fun session(id: String): RuntimeSession? = state.value.sessions.firstOrNull { it.id == id }

    fun notificationTarget(id: String): RuntimeSession? {
        val listed = state.value.sessions.filterNot { it.hidden }
        return listed.firstOrNull { it.id == id } ?: listed.firstOrNull { it.restoredFrom == id && it.isOwner }
    }

    fun reset() {
        state.value = TerminalsState()
        openResults.value = emptyMap()
        opening.clear()
        listing = null
        watching = null
        restoreFaces()
    }

    private fun restoreFaces() {
        savedFaces = loadFaces()?.let {
            runCatching { RuntimeJson.decodeFromString(ListSerializer(SavedFace.serializer()), it) }.getOrNull()
        }.orEmpty()
        faces.value = savedFaces.associate { it.id to it.pick }
    }

    private fun keepFaces(kept: List<SavedFace>) {
        if (kept == savedFaces) return
        savedFaces = kept
        faces.value = kept.associate { it.id to it.pick }
        saveFaces(RuntimeJson.encodeToString(ListSerializer(SavedFace.serializer()), kept))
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
        val visible = next?.let { listOf(JsonPrimitive(it)) }.orEmpty()
        commands.perform(
            "session.visible",
            mapOf(
                "sessionIds" to JsonArray(visible),
                "watching" to JsonPrimitive(next != null)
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

    fun pick(face: TerminalFace, sessionId: String, own: TerminalFace?) {
        val current = session(sessionId)
        val picked = SavedFace(sessionId, FacePick(face, own), current?.ownerUserId, current?.hostDeviceId)
        keepFaces((savedFaces.filter { it.id != sessionId } + picked).takeLast(64))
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
        followFaces(received)
    }

    // The pick of a terminal that the list does not have stays, because its computer can be away.
    private fun followFaces(received: List<RuntimeSession>) {
        keepFaces(
            savedFaces.mapNotNull { saved ->
                val session = received.firstOrNull { it.id == saved.id }
                    ?: received.firstOrNull {
                        it.restoredFrom == saved.id && it.ownerUserId == saved.owner && it.hostDeviceId == saved.host
                    }
                    ?: return@mapNotNull saved
                saved.copy(id = session.id, owner = session.ownerUserId, host = session.hostDeviceId)
                    .takeIf { session.keeps(saved.pick) }
            }
        )
    }

    private fun settleList(event: RuntimeEvent) {
        if (listing == null || event.string("requestId") != listing) return
        listing = null
        state.update { it.copy(listed = true) }
    }
}
