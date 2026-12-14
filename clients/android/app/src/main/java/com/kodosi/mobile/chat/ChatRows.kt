package com.kodosi.mobile.chat

data class ChatRow(val id: String, val at: Long, val kind: Kind) {
    sealed interface Kind {
        data class Person(
            val text: String,
            val by: ChatPerson?,
            val relay: ChatRelay?,
            val mentions: List<ChatMention>,
            val handoff: ChatMention?,
            val pictures: List<ChatPicture>,
            val files: List<ChatFile>
        ) : Kind

        data class Answer(val text: String, val live: Boolean, val end: End? = null) : Kind

        data class Plan(val text: String, val live: Boolean, val end: End? = null) : Kind

        data class Work(val items: List<ChatItem>, val ms: Long = 0) : Kind

        data class Reasoning(val text: String, val live: Boolean) : Kind

        data class CanvasFile(val key: String, val name: String) : Kind

        data class Sources(val sources: List<ChatSource>) : Kind

        data class Pictures(val pictures: List<ChatPicture>, val text: String) : Kind

        data class Ended(val end: End, val words: String? = null) : Kind

        data class Note(val note: ChatNote) : Kind
    }

    data class End(val how: TurnEnd = TurnEnd.DONE, val ms: Long = 0) {
        val says: Boolean get() = how != TurnEnd.DONE || ms >= LONG_TURN_MS
    }

    companion object {
        const val LONG_TURN_MS = 30_000L

        fun rows(items: List<ChatItem>, live: Boolean, starting: ChatQueued? = null): List<ChatRow> = buildList {
            val turn = mutableListOf<ChatItem>()

            fun fold(ended: Boolean, close: ChatItem? = null, end: End = End()) {
                if (turn.isEmpty() && !(close != null && end.says)) {
                    return
                }
                // Public replies keep their place when a tool starts and when history is replayed.
                val lastReply = if (ended) turn.indexOfLast { it.answers } else turn.lastIndex
                val work = mutableListOf<ChatItem>()
                var groups = 0
                var group = 0
                var reply = -1
                val outputs = mutableListOf<ChatRow>()
                val citations = mutableListOf<ChatSource>()
                var firstSource: ChatItem? = null

                fun endWork() {
                    val first = work.firstOrNull() ?: return
                    group = size
                    groups++
                    add(ChatRow("work.${first.id}", first.at, Kind.Work(work.toList())))
                    work.clear()
                }

                for ((index, item) in turn.withIndex()) {
                    val kind = when (val body = item.body) {
                        is ChatBody.Text -> {
                            if (body.text.isEmpty() && !(body.live && !ended)) continue
                            Kind.Answer(body.text, body.live && !ended)
                        }

                        is ChatBody.Tool -> {
                            val text = (body.tool.detail as? ChatToolDetail.Plan)?.text
                            if (index != lastReply || body.tool.state == ChatToolState.ASKING || text.isNullOrEmpty()) {
                                work += item
                                continue
                            }
                            Kind.Plan(text, body.tool.state.isOpen && !ended)
                        }

                        is ChatBody.Reasoning -> {
                            if (body.text.isEmpty()) continue
                            if (ended || !body.live) {
                                work += item
                                continue
                            }
                            Kind.Reasoning(body.text, true)
                        }

                        is ChatBody.CanvasFile -> Kind.CanvasFile(body.key, body.name)

                        is ChatBody.Pictures -> Kind.Pictures(body.pictures, body.text)

                        is ChatBody.Sources -> {
                            if (body.sources.isEmpty()) continue
                            val earlierReply = index < lastReply && turn.getOrNull(index - 1)?.answers == true
                            if (ended && !earlierReply) {
                                if (firstSource == null) firstSource = item
                                citations += body.sources
                                continue
                            }
                            Kind.Sources(body.sources)
                        }

                        else -> continue
                    }
                    val row = ChatRow(item.id, item.at, kind)
                    if (ended && (kind is Kind.CanvasFile || kind is Kind.Pictures)) {
                        outputs += row
                    } else {
                        endWork()
                        if (kind is Kind.Answer || kind is Kind.Plan) reply = size
                        add(row)
                    }
                }
                endWork()
                turn.clear()
                if (!ended) return
                addAll(outputs)
                firstSource?.let { add(ChatRow(it.id, it.at, Kind.Sources(citations))) }

                var footer = end
                if (groups == 1 && (reply >= 0 || !end.says)) {
                    val row = this[group]
                    val work = row.kind as Kind.Work
                    if (work.items.any { it.body is ChatBody.Tool }) {
                        this[group] = row.copy(kind = work.copy(ms = end.ms))
                        footer = end.copy(ms = 0)
                    } else if (reply == group + 1 && work.items.size == 1 && row.at > 0 && this[reply].at > row.at) {
                        val elapsed = this[reply].at - row.at
                        if (elapsed <= end.ms) this[group] = row.copy(kind = work.copy(ms = elapsed))
                    }
                }
                if (reply < 0) {
                    if (close != null && end.says) add(ChatRow(close.id, close.at, Kind.Ended(end)))
                    return
                }
                val row = this[reply]
                val words: String
                val final = when (val kind = row.kind) {
                    is Kind.Answer -> {
                        words = kind.text
                        kind.copy(end = footer)
                    }

                    is Kind.Plan -> {
                        words = kind.text
                        kind.copy(end = footer)
                    }

                    else -> return
                }
                if (reply == lastIndex) {
                    this[reply] = row.copy(kind = final)
                } else {
                    add(ChatRow("foot.${row.id}", row.at, Kind.Ended(footer, words)))
                }
            }
            for (item in items) {
                when (val body = item.body) {
                    is ChatBody.Person -> {
                        fold(ended = true)
                        add(
                            ChatRow(
                                item.id,
                                item.at,
                                Kind.Person(
                                    body.text,
                                    body.by,
                                    body.relay,
                                    body.mentions,
                                    body.handoff,
                                    body.pictures,
                                    body.files
                                )
                            )
                        )
                    }

                    is ChatBody.Text, is ChatBody.Tool, is ChatBody.Pictures, is ChatBody.Reasoning,
                    is ChatBody.CanvasFile, is ChatBody.Sources -> turn += item

                    is ChatBody.Turn -> fold(ended = true, close = item, end = End(body.end, body.ms))

                    is ChatBody.Note -> {
                        fold(ended = true)
                        add(ChatRow(item.id, item.at, Kind.Note(body.note)))
                    }
                }
            }
            fold(ended = !live)
            starting?.let { waiting ->
                add(
                    ChatRow(
                        waiting.id,
                        0L,
                        Kind.Person(
                            waiting.text,
                            waiting.by,
                            null,
                            waiting.mentions,
                            waiting.handoff,
                            waiting.pictures,
                            waiting.files
                        )
                    )
                )
            }
        }
    }
}

private val ChatItem.answers: Boolean
    get() = when (val body = body) {
        is ChatBody.Text -> body.text.isNotEmpty()

        is ChatBody.Tool ->
            body.tool.state != ChatToolState.ASKING &&
                !(body.tool.detail as? ChatToolDetail.Plan)?.text.isNullOrEmpty()

        else -> false
    }

val List<ChatItem>.tools: List<ChatTool> get() = mapNotNull { (it.body as? ChatBody.Tool)?.tool }
