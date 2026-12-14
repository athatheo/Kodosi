package com.kodosi.mobile.dosi

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import com.kodosi.mobile.account.AccountState
import com.kodosi.mobile.account.Device
import com.kodosi.mobile.chat.ChatWriting
import com.kodosi.mobile.chat.DraftAttachment
import com.kodosi.mobile.chat.DraftFile
import com.kodosi.mobile.chat.DraftPicture
import com.kodosi.mobile.runtime.CommandSink
import com.kodosi.mobile.runtime.RuntimeEvent
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.runtime.flag
import com.kodosi.mobile.runtime.objects
import com.kodosi.mobile.runtime.string
import com.kodosi.mobile.runtime.strings
import com.kodosi.mobile.runtime.value
import com.kodosi.mobile.sessions.RuntimeSession
import com.kodosi.mobile.ui.DosiMood
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonObject

@Serializable
data class DosiComputer(val device: String, val name: String)

@Serializable
data class DosiItem(
    val id: String,
    val turn: String,
    val body: JsonObject,
    val computer: String? = null,
    val at: Long = 0L
)

data class DosiCanvasTarget(val session: String, val key: String, val fileName: String)

data class DosiRow(
    val key: String,
    val items: List<DosiItem>,
    val kind: Kind = Kind.ITEM,
    val startsTurn: Boolean = false,
    val shown: DosiCanvasTarget? = null,
    val footerText: String? = null,
    val footerItemId: String? = null
) {
    enum class Kind { ITEM, WORK, FILE, FOOTER }

    fun matchTargets(query: String): List<String> {
        if (kind == Kind.FOOTER) return emptyList()
        val matched = items.mapNotNull { item ->
            if (itemMatches(item, query)) item.id else null
        }
        if (matched.isNotEmpty()) return matched
        if (shown?.fileName?.contains(query, ignoreCase = true) == true) return listOf(key)
        return emptyList()
    }

    companion object {
        private fun itemMatches(item: DosiItem, query: String): Boolean {
            val body = item.body
            val target = (body["target"] as? JsonObject)?.string("value")
            return (
                listOfNotNull(body.string("text"), body.string("output"), body.string("question"), target) +
                    body.strings("options") + body.strings("answer") +
                    body.objects("attachments").mapNotNull { it.string("name") }
                ).any { it.contains(query, ignoreCase = true) }
        }
    }
}

fun DosiState.rows(): List<DosiRow> = buildList {
    val files = mutableMapOf<Pair<String, String>, Int>()
    val liveTurn = if (busy) items.lastOrNull()?.turn else null

    fun appendFile(item: DosiItem, target: DosiCanvasTarget, starts: Boolean): Boolean {
        val k = target.session to target.key
        val previous = files[k]
        return if (previous != null) {
            val receipt = this[previous]
            this[previous] = receipt.copy(items = receipt.items + item)
            starts
        } else {
            files[k] = size
            add(DosiRow(item.id, listOf(item), DosiRow.Kind.FILE, startsTurn = starts, shown = target))
            false
        }
    }

    var index = 0
    while (index < items.size) {
        val first = items[index]
        if (first.body.string("kind") == "person") {
            add(DosiRow(first.id, listOf(first), DosiRow.Kind.ITEM, startsTurn = true))
            index += 1
            continue
        }
        val turnItems = mutableListOf(first)
        while (index + 1 < items.size) {
            val next = items[index + 1]
            if (next.body.string("kind") == "person" || next.turn != first.turn || next.computer != first.computer) {
                break
            }
            index += 1
            turnItems += next
        }
        index += 1

        var starts = true
        val isLiveTurn = liveTurn == first.turn
        if (!isLiveTurn) {
            val finalTextIndex = turnItems.indexOfLast {
                it.body.string("kind") == "text" && !it.body.string("text").isNullOrEmpty()
            }.takeIf { it >= 0 }
            val trail = mutableListOf<DosiItem>()
            val turnFiles = mutableListOf<Pair<DosiItem, DosiCanvasTarget>>()
            val openQuestions = mutableListOf<DosiItem>()
            val notices = mutableListOf<DosiItem>()
            var finalText: DosiItem? = null

            turnItems.forEachIndexed { i, item ->
                if (i == finalTextIndex) {
                    finalText = item
                    return@forEachIndexed
                }
                val target = canvasShowing(item)
                if (target != null) {
                    turnFiles += item to target
                    return@forEachIndexed
                }
                when (item.body.string("kind")) {
                    "reasoning" -> if (!item.body.string("text").isNullOrEmpty()) trail += item

                    "tool" -> trail += item

                    "text" -> if (!item.body.string("text").isNullOrEmpty()) trail += item

                    "question" -> {
                        val answered = item.body["answer"]?.toString()?.takeIf { it != "null" } != null
                        if (answered) trail += item else openQuestions += item
                    }

                    "notice" -> notices += item
                }
            }

            if (trail.isNotEmpty()) {
                add(DosiRow("work.${trail.first().id}", trail.toList(), DosiRow.Kind.WORK, startsTurn = starts))
                starts = false
            }
            val ans = finalText
            if (ans != null) {
                add(DosiRow(ans.id, listOf(ans), DosiRow.Kind.ITEM, startsTurn = starts))
                starts = false
            }
            for ((item, target) in turnFiles) {
                starts = appendFile(item, target, starts)
            }
            if (ans != null && turnFiles.isNotEmpty() && !ans.body.flag("live")) {
                val words = ans.body.string("text").orEmpty()
                if (words.isNotEmpty()) {
                    add(
                        DosiRow(
                            "foot.${ans.id}",
                            emptyList(),
                            DosiRow.Kind.FOOTER,
                            footerText = words,
                            footerItemId = ans.id
                        )
                    )
                }
            }
            for (q in openQuestions) {
                add(DosiRow(q.id, listOf(q), DosiRow.Kind.ITEM, startsTurn = starts))
                starts = false
            }
            for (n in notices) {
                add(DosiRow(n.id, listOf(n), DosiRow.Kind.ITEM, startsTurn = starts))
                starts = false
            }
        } else {
            val work = mutableListOf<DosiItem>()
            fun flushWork() {
                val head = work.firstOrNull() ?: return
                add(DosiRow("work.${head.id}", work.toList(), DosiRow.Kind.WORK, startsTurn = starts))
                starts = false
                work.clear()
            }
            turnItems.forEachIndexed { i, item ->
                val target = canvasShowing(item)
                if (target != null) {
                    flushWork()
                    starts = appendFile(item, target, starts)
                    return@forEachIndexed
                }
                when (item.body.string("kind")) {
                    "reasoning" -> {
                        if (!item.body.string("text").isNullOrEmpty()) {
                            if (item.body.flag("live")) {
                                flushWork()
                                add(DosiRow(item.id, listOf(item), DosiRow.Kind.ITEM, startsTurn = starts))
                                starts = false
                            } else {
                                work += item
                            }
                        }
                    }

                    "tool" -> work += item

                    "text" -> {
                        if (item.body.flag("live") || i == turnItems.lastIndex) {
                            flushWork()
                            add(DosiRow(item.id, listOf(item), DosiRow.Kind.ITEM, startsTurn = starts))
                            starts = false
                        } else if (!item.body.string("text").isNullOrEmpty()) {
                            work += item
                        }
                    }

                    "question" -> {
                        val answered = item.body["answer"]?.toString()?.takeIf { it != "null" } != null
                        if (answered) {
                            work += item
                        } else {
                            flushWork()
                            add(DosiRow(item.id, listOf(item), DosiRow.Kind.ITEM, startsTurn = starts))
                            starts = false
                        }
                    }

                    "notice" -> {
                        flushWork()
                        add(DosiRow(item.id, listOf(item), DosiRow.Kind.ITEM, startsTurn = starts))
                        starts = false
                    }
                }
            }
            flushWork()
        }
    }
}

@Serializable
data class DosiSnapshot(
    val state: String,
    val shared: Boolean,
    val syncProblem: String? = null,
    val items: List<DosiItem> = emptyList(),
    val earlier: Boolean = false,
    val queued: List<JsonObject> = emptyList(),
    val asks: List<JsonObject> = emptyList(),
    val last: DosiComputer? = null,
    val conversation: JsonObject? = null
)

data class DosiState(
    val snapshot: DosiSnapshot? = null,
    val items: List<DosiItem> = emptyList(),
    val earlier: Boolean = false,
    val seenTurn: String? = null,
    val canvases: List<RuntimeSession> = emptyList(),
    val device: String? = null,
    val asked: String? = null
) {
    val busy: Boolean get() = snapshot?.state in setOf("working", "stopping")
    val connected: Boolean get() = snapshot?.shared == true && (snapshot.state == "idle" || busy)
    val questions: List<DosiItem> get() = items.filter {
        it.body.string("kind") == "question" &&
            it.body["answer"].toString() == "null"
    }
    val badge: Int get() = questions.size.takeIf { it > 0 } ?: if (
        !busy && items.lastOrNull()?.let { it.turn != seenTurn && it.body.string("kind") != "person" } == true
    ) {
        1
    } else {
        0
    }
}

fun DosiState.mood(listening: Boolean = false): DosiMood {
    val last = items.lastOrNull()?.body
    return when (snapshot?.state) {
        null, "off" -> DosiMood.OFF

        "stopping" -> DosiMood.STOPPING

        "idle" -> when {
            questions.isNotEmpty() -> DosiMood.ASKING
            last?.string("kind") == "notice" && last.string("tone") != "stopped" -> DosiMood.STUCK
            listening -> DosiMood.LISTENING
            else -> DosiMood.RESTING
        }

        "working" -> {
            val kind = last?.string("kind")
            val live = last?.flag("live") == true
            when {
                kind == "reasoning" && live -> DosiMood.THINKING

                kind == "text" && live -> DosiMood.TALKING

                kind == "question" -> DosiMood.ASKING

                kind == "tool" && last.string("status") == "running" ->
                    if (last.string("action") in READS) DosiMood.READING else DosiMood.WORKING

                else -> DosiMood.THINKING
            }
        }

        else -> DosiMood.RESTING
    }
}

private val READS = setOf("look", "read", "wait", "search", "fetch")

fun DosiState.computers(account: AccountState): List<DosiComputer> {
    val selected = account.otherDevice(device)
    val last = account.otherDevice(snapshot?.last?.device)
    return (account.computers + listOfNotNull(selected, last))
        .distinctBy(Device::deviceId)
        .map { DosiComputer(it.deviceId, it.label) }
}

internal fun DosiState.talkComputer(account: AccountState): DosiComputer? {
    if (!account.isReady || !account.online || !connected) return null
    return computer(account)?.takeIf { it.device in account.onlineHosts }
}

internal fun DosiState.mayContinueTalk(account: AccountState, computer: DosiComputer): Boolean =
    account.isReady && connected && account.otherDevice(computer.device) != null

fun DosiState.computer(account: AccountState): DosiComputer? {
    val computers = computers(account)
    return computers.firstOrNull { it.device == device }
        ?: computers.firstOrNull { it.device == snapshot?.last?.device } ?: computers.firstOrNull()
}

fun DosiState.canvas(account: AccountState, talking: DosiComputer? = null): RuntimeSession? =
    (talking ?: computer(account))?.let { chosen ->
        canvases.firstOrNull { it.hostDeviceId == chosen.device && it.isOwner && it.ownerUserId == account.userId }
    }

val DosiItem.showsOnCanvas: Boolean
    get() = body.string("action") == "show" &&
        (body["target"] as? JsonObject)?.string("kind") in setOf("file", "url", "tool")

fun DosiState.canvasShowing(item: DosiItem): DosiCanvasTarget? {
    val target = item.body["target"] as? JsonObject ?: return null
    if (item.body.string("kind") != "tool" || item.body.string("action") != "show" || target.string("kind") != "file" ||
        item.body.string("status") != "done"
    ) {
        return null
    }
    val computer = item.computer?.takeIf(String::isNotBlank) ?: return null
    val session = canvases.singleOrNull { it.dosi && it.isOwner && it.hostName == computer } ?: return null
    val file = session.canvas?.shownFileTarget(target.string("value").orEmpty(), session.workingDir) ?: return null
    return DosiCanvasTarget(session.id, file.key, file.name)
}

fun DosiState.sectionShowing(item: DosiItem, account: AccountState): RuntimeSession? {
    val kind = (item.body["target"] as? JsonObject)?.string("kind")
    if (!item.showsOnCanvas || (kind != "url" && kind != "tool")) return null
    val owners = canvases.filter { it.dosi && it.isOwner && it.hostName == item.computer }
    return owners.firstOrNull { it.canvas?.shownSection(item.body) != null } ?: owners.firstOrNull() ?: canvas(account)
}

private val DosiItem.growingWords: String?
    get() = body.string("text")?.takeIf { body.flag("live") && body.string("kind") in setOf("text", "reasoning") }

private fun DosiItem.withoutWords() = copy(body = JsonObject(body - "text"))

class DosiStore(private val commands: CommandSink, private val scope: CoroutineScope) {
    val state: StateFlow<DosiState>
        field = MutableStateFlow(DosiState())
    internal var draft by mutableStateOf(DosiDraft(scope))
        private set

    private class Growing(val writing: ChatWriting, val rest: DosiItem) {
        var latest: DosiItem? = null
    }

    private val growing = HashMap<String, Growing>()

    fun writing(id: String): ChatWriting? = growing[id]?.writing

    private fun grows(item: DosiItem): Boolean {
        val known = growing[item.id] ?: return false
        val words = item.growingWords ?: return false
        val had = known.writing.text
        if (had.isEmpty() || !words.startsWith(had) || item.withoutWords() != known.rest) return false
        known.latest = item
        known.writing.set(words)
        return true
    }

    // Token updates go straight to their row. Before publishing a structural
    // change, bring the other rows up to date so corrections can shorten text.
    private fun List<DosiItem>.current(extra: Int): ArrayList<DosiItem> {
        val result = ArrayList<DosiItem>(size + extra)
        if (growing.values.any { it.latest != null }) return mapTo(result) { growing[it.id]?.latest ?: it }
        result.addAll(this)
        return result
    }

    private fun follow(items: List<DosiItem>) {
        val turn = items.lastOrNull()?.turn
        val live = items.asReversed().takeWhile { it.turn == turn }.filter { it.growingWords != null }
        growing.keys.retainAll(live.mapTo(HashSet()) { it.id })
        for (item in live) {
            val words = item.growingWords ?: continue
            val writing = growing[item.id]?.writing ?: ChatWriting(words)
            writing.set(words)
            growing[item.id] = Growing(writing, item.withoutWords())
        }
    }

    fun reset() {
        state.value = DosiState()
        growing.clear()
        clearDraft()
    }

    internal fun clearDraft() {
        draft.close()
        draft = DosiDraft(scope)
    }

    fun pick(device: String) = state.update { it.copy(device = device) }

    fun ask(words: String) = state.update { it.copy(asked = words) }

    fun asked() = state.update { it.copy(asked = null) }

    fun receive(event: RuntimeEvent) {
        when (event.type) {
            "dosi.canvases" -> {
                val canvases = event.value<List<RuntimeSession>>("canvases")
                state.update { it.copy(canvases = canvases) }
            }

            "dosi.snapshot" -> {
                val next = event.value<DosiSnapshot>("dosi")
                val replaced = next.conversation?.string("id") != state.value.snapshot?.conversation?.string("id")
                if (replaced) growing.clear()
                state.update { previous ->
                    val first = next.items.firstOrNull()?.id
                    val start = if (!replaced && next.earlier) previous.items.indexOfFirst { it.id == first } else -1
                    previous.copy(
                        snapshot = next,
                        items = if (start > 0) {
                            previous.items.subList(0, start).current(next.items.size).apply { addAll(next.items) }
                        } else {
                            next.items
                        },
                        earlier = if (start >= 0) previous.earlier else next.earlier,
                        seenTurn = if (previous.snapshot == null && next.state !in setOf("working", "stopping")) {
                            next.items.lastOrNull()?.turn
                        } else {
                            previous.seenTurn
                        }
                    )
                }
                follow(state.value.items)
            }

            "dosi.item" -> {
                val item = event.value<DosiItem>("item")
                if (grows(item)) return
                state.update {
                    val items = it.items.current(1)
                    val index = items.indexOfLast { old -> old.id == item.id }
                    if (index < 0) items.add(item) else items[index] = item
                    it.copy(items = items)
                }
                follow(state.value.items)
            }
        }
    }

    fun see() = state.update { it.copy(seenTurn = it.items.lastOrNull()?.turn) }

    internal fun canSubmit(account: AccountState): Boolean {
        val current = state.value
        if (!account.isReady || !account.online || !current.connected || current.computer(account) == null) return false
        if (draft.attachments.items.isEmpty()) return true
        val canvas = current.canvas(account) ?: return false
        return canvas.isConnected && canvas.hostDeviceId in account.onlineHosts
    }

    internal fun submit(account: AccountState) {
        if (!canSubmit(account)) return
        val computer = state.value.computer(account) ?: return
        draft.submit { words, attachments -> send(words, computer, attachments) }
    }

    suspend fun send(text: String, computer: DosiComputer) = send(text, computer, emptyList())

    internal suspend fun send(text: String, computer: DosiComputer, attachments: List<DraftAttachment>) {
        val paths = if (attachments.isEmpty()) {
            emptyMap()
        } else {
            fields(
                "pictures" to attachments.filterIsInstance<DraftPicture>().map { it.file.absolutePath },
                "files" to attachments.filterIsInstance<DraftFile>().map { it.file.absolutePath }
            )
        }
        commands.request("dosi.send", fields("text" to text.trim(), "device" to computer.device) + paths)
    }

    fun stop() = commands.perform("dosi.stop")

    suspend fun answer(item: DosiItem, choices: List<String>) {
        if (item !in state.value.questions) return
        commands.request("dosi.answer", fields("itemId" to item.id, "choices" to choices))
    }

    suspend fun renew() {
        commands.request("dosi.new")
    }

    fun takeBack(id: String) = commands.perform("dosi.unqueue", fields("queuedId" to id))

    suspend fun earlier() {
        val first = state.value.items.firstOrNull()?.id ?: return
        val page = commands.request("dosi.history", fields("before" to first)).value<JsonObject>("page")
        if (state.value.items.firstOrNull()?.id != first) return
        val items = page.objects("items").map {
            com.kodosi.mobile.runtime.RuntimeJson.decodeFromJsonElement(DosiItem.serializer(), it)
        }
        state.update { old ->
            val known = old.items.mapTo(HashSet()) { it.id }
            old.copy(
                items = items.filter { known.add(it.id) } + old.items,
                earlier = page.flag("earlier")
            )
        }
    }
}
