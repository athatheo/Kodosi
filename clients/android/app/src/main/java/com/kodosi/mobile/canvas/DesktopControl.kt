package com.kodosi.mobile.canvas

import com.kodosi.mobile.runtime.RuntimeJson
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.sessions.RuntimeSession
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.launch
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.decodeFromJsonElement

internal val RuntimeSession.hasPrivateDesktop: Boolean
    get() = isOwner && canControl && !stalled && sharedWith.isEmpty() && projectId == null

internal val RuntimeSession.hasDesktopRun: Boolean
    get() = hasPrivateDesktop && canvas?.desktopRevision != null

@Serializable
data class DesktopState(
    val phase: String,
    val generation: Long,
    val revision: Long?,
    val run: String?,
    val window: String?,
    val activity: String?,
    val mine: Boolean,
    val inputGeneration: Long?,
    val canResume: Boolean,
    val watching: List<String>,
    val driver: String?,
    val watchable: Boolean,
    val result: String?,
    val computer: Computer? = null,
    val decisions: Boolean = false,
    val controls: List<Control> = emptyList(),
    val target: String? = null,
    val choice: String? = null
) {
    @Serializable
    data class Computer(val device: String, val name: String)

    @Serializable
    data class Control(val reference: String, val label: String, val kind: String)

    @Serializable
    data class Marker(
        val x: Float,
        val y: Float,
        val width: Float,
        val height: Float,
        val action: String,
        val step: Int,
        val note: String?,
        val verified: Boolean
    )

    val mayWatch get() = watchable && run != null && when (phase) {
        "agent", "human", "paused", "live" -> true
        else -> false
    }
}

internal class LiveTurn(val run: String, val generation: Long, val device: String?) {
    fun owns(state: DesktopState?): Boolean = state != null && state.run == run && state.generation == generation &&
        state.computer?.device == device && state.phase == "live" && state.mine
}

internal class DesktopControl(
    private val canvas: CanvasStore,
    private var entry: RuntimeSession,
    private val scope: CoroutineScope
) {
    val incarnation = entry.incarnationId
    val state = MutableStateFlow<DesktopState?>(null)
    val watching = MutableStateFlow(false)
    val takeover = MutableStateFlow<LiveTurn?>(null)
    val changing = MutableStateFlow(false)
    val failure = MutableStateFlow<String?>(null)
    val decisions = MutableStateFlow(false)
    private val account = canvas.account
    private var revision: Long? = null
    private var closed = false
    private var reading = false
    private var operation = 0
    private var launch = 0
    private var starting: Int? = null
    private val available get() = !closed && canvas.account == account && entry.hasPrivateDesktop
    val needsState get() = (revision ?: 0) > (state.value?.revision ?: 0)

    fun observe(session: RuntimeSession) {
        val changed = session.program != entry.program || session.programAccount != entry.programAccount ||
            session.hostDeviceId != entry.hostDeviceId || session.ownerUserId != entry.ownerUserId
        entry = session
        if (!available) return clear()
        if (changed) {
            decisions.value = false
            endTakeover()
        }
        val next = session.canvas?.desktopRevision
        if (revision == next) return
        revision = next
        if (next == null) return clear()
        if (needsState) refresh()
    }

    private fun clear() {
        revision = null
        operation++
        changing.value = false
        decisions.value = false
        launch++
        takeover.value = null
        watching.value = false
        state.value = null
        failure.value = null
    }

    fun close(ended: Boolean = false) {
        if (ended && available && starting == launch) canvas.reportTakeoverFailure()
        closed = true
        clear()
    }

    private suspend fun ask(intent: JsonObject): DesktopState {
        currentCoroutineContext().ensureActive()
        if (!available) throw CancellationException()
        val reply = canvas.ask(entry.id, fields("type" to "desktop", "intent" to intent))
        if (!available) throw CancellationException()
        return RuntimeJson.decodeFromJsonElement(checkNotNull(reply["state"]))
    }

    fun watch() {
        watching.value = available && state.value?.mayWatch == true
    }

    fun stop() {
        launch++
        takeover.value = null
        watching.value = false
        val run = state.value?.run ?: return
        request(fields("do" to "stop", "run" to run))
    }

    fun hide() {
        watching.value = false
        endTakeover()
    }

    fun resume() {
        val current = state.value ?: return
        if (!current.canResume || changing.value) return
        launch++
        takeover.value = null
        request(fields("do" to "resume", "run" to current.run, "generation" to current.generation))
    }

    suspend fun liveReady(): Boolean {
        if (!available || takeover.value != null) return false
        val attempt = launch
        val ready = try {
            ask(fields("do" to "liveReady")).decisions
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (_: Exception) {
            false
        }
        if (attempt != launch || !available) return false
        decisions.value = ready
        return ready
    }

    fun startTakeover(source: DesktopState) {
        val current = state.value ?: return
        if (!decisions.value || changing.value || !watching.value || !current.mayWatch ||
            current.inputGeneration == null ||
            current.phase == "live" || current.run != source.run || current.generation != source.generation ||
            current.computer?.device != source.computer?.device
        ) {
            return
        }
        val attempt = ++launch
        starting = attempt
        request(fields("do" to "liveStart", "run" to source.run, "generation" to source.generation)) { next ->
            val grant = LiveTurn(requireNotNull(current.run), current.generation + 1, current.computer?.device)
            if (!grant.owns(next) || !grant.owns(state.value)) {
                if (attempt == launch) {
                    if (next.run == null || next.phase == "stopping") {
                        canvas.reportTakeoverFailure()
                    } else {
                        failure.value = canvas.takeoverFailed
                    }
                }
                return@request
            }
            if (attempt != launch || !watching.value || state.value?.watchable != true) return@request stop()
            takeover.value = grant
        }
    }

    fun endTakeover() {
        launch++
        val active = takeover.value ?: return
        takeover.value = null
        if (active.owns(state.value)) stop()
    }

    fun closeTakeover() {
        if (state.value?.canResume == true) resume() else stop()
    }

    fun canDirect(grant: LiveTurn) = available && takeover.value === grant && grant.owns(state.value) &&
        watching.value && state.value?.watchable == true

    suspend fun liveRequest(grant: LiveTurn, action: String, vararg extra: Pair<String, Any?>): DesktopState {
        if (!canDirect(grant)) throw CancellationException()
        val answer = ask(fields("do" to action, "run" to grant.run, "generation" to grant.generation, *extra))
        if (!canDirect(grant)) throw CancellationException()
        if (!grant.owns(answer)) {
            takeover.value = null
            refresh()
            throw CancellationException()
        }
        if (!answer.watchable) {
            endTakeover()
            throw CancellationException()
        }
        return answer
    }

    private fun accept(answer: DesktopState) {
        val previous = state.value
        if (revision != null && (previous?.revision ?: 0) > (answer.revision ?: 0)) return
        if (takeover.value?.owns(answer) == false) takeover.value = null
        if (previous?.run != answer.run || previous?.computer?.device != answer.computer?.device ||
            !answer.watchable || answer.phase == "stopping"
        ) {
            watching.value = false
        }
        state.value = answer
        if (takeover.value != null && !answer.watchable) endTakeover()
    }

    fun renew() {
        endTakeover()
        if (!available || changing.value || !needsState) return
        if (reading) operation++ else refresh()
    }

    fun retryState() {
        if (!changing.value && needsState) refresh()
    }

    private fun refresh(retry: Boolean = true) = request(fields("do" to "state"), refresh = true, retry = retry)

    private fun request(
        intent: JsonObject,
        refresh: Boolean = false,
        retry: Boolean = false,
        after: ((DesktopState) -> Unit)? = null
    ) {
        if (!available || (refresh && reading)) return
        val action = if (refresh) operation else ++operation
        val wanted = revision
        if (refresh) reading = true else changing.value = true
        scope.launch {
            try {
                if (action != operation) return@launch
                val answer = ask(intent)
                if (action != operation) return@launch
                if (refresh && (answer.revision ?: 0) < (revision ?: 0)) {
                    if (!retry && wanted == revision) failure.value = canvas.unavailable
                    return@launch
                }
                accept(answer)
                failure.value = null
                after?.invoke(answer)
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (_: Exception) {
                if (action == operation && (!refresh || wanted == revision)) {
                    endTakeover()
                    failure.value = canvas.unavailable
                }
            } finally {
                if (refresh) {
                    reading = false
                } else if (action == operation) {
                    // A read started during the command may predate its result.
                    operation++
                    changing.value = false
                    starting = null
                }
                if (available && needsState) {
                    if (!refresh || action != operation || wanted != revision) {
                        refresh()
                    } else if (retry) {
                        scope.launch {
                            delay(1000)
                            if (action == operation && wanted == revision && needsState) refresh(retry = false)
                        }
                    }
                }
            }
        }
    }
}
