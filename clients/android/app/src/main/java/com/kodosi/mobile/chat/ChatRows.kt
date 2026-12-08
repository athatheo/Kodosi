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
                    turn.clear()
                    return
                }
                val answer = when {
                    ended -> turn.indexOfLast { it.answers }.takeIf { it >= 0 }
                    turn.lastOrNull()?.answers == true -> turn.lastIndex
                    else -> null
                }

                if (ended) {
                    val trail = mutableListOf<ChatItem>()
                    val outputs = mutableListOf<ChatRow>()
                    val citations = mutableListOf<ChatSource>()
                    var citationsId: String? = null
                    var citationsAt = 0L
                    var finalAnswer: ChatRow? = null

                    turn.forEachIndexed { index, item ->
                        if (index == answer) {
                            finalAnswer = answerRow(item, End(how = end.how, ms = 0))
                            return@forEachIndexed
                        }
                        when (val body = item.body) {
                            is ChatBody.Reasoning -> if (body.text.isNotEmpty()) trail += item

                            is ChatBody.Tool -> trail += item

                            is ChatBody.Text -> if (body.text.isNotEmpty()) trail += item

                            is ChatBody.CanvasFile ->
                                outputs +=
                                    ChatRow(item.id, item.at, Kind.CanvasFile(body.key, body.name))

                            is ChatBody.Pictures ->
                                outputs +=
                                    ChatRow(item.id, item.at, Kind.Pictures(body.pictures, body.text))

                            is ChatBody.Sources -> {
                                if (citationsId == null) {
                                    citationsId = item.id
                                    citationsAt = item.at
                                }
                                citations += body.sources
                            }

                            else -> Unit
                        }
                    }

                    val hasTrailing = outputs.isNotEmpty() || (citationsId != null && citations.isNotEmpty())
                    val footerEnd = End(how = end.how, ms = if (trail.isEmpty()) end.ms else 0L)
                    var footerWords: String? = null
                    var footerId: String? = null
                    var footerAt = 0L
                    finalAnswer?.let { ans ->
                        if (hasTrailing) {
                            when (val k = ans.kind) {
                                is Kind.Answer -> {
                                    finalAnswer = ans.copy(kind = k.copy(end = null))
                                    footerWords = k.text
                                    footerId = "foot.${ans.id}"
                                    footerAt = ans.at
                                }

                                is Kind.Plan -> {
                                    finalAnswer = ans.copy(kind = k.copy(end = null))
                                    footerWords = k.text
                                    footerId = "foot.${ans.id}"
                                    footerAt = ans.at
                                }

                                else -> Unit
                            }
                        } else if (trail.isEmpty()) {
                            finalAnswer = when (val k = ans.kind) {
                                is Kind.Answer -> ans.copy(kind = k.copy(end = footerEnd))
                                is Kind.Plan -> ans.copy(kind = k.copy(end = footerEnd))
                                else -> ans
                            }
                        }
                    }
                    val firstTrail = trail.firstOrNull()
                    if (firstTrail != null) {
                        add(ChatRow("work.${firstTrail.id}", firstTrail.at, Kind.Work(trail.toList(), ms = end.ms)))
                    }
                    finalAnswer?.let { add(it) }
                    addAll(outputs)
                    val srcId = citationsId
                    if (srcId != null && citations.isNotEmpty()) {
                        add(ChatRow(srcId, citationsAt, Kind.Sources(citations.toList())))
                    }
                    val fId = footerId
                    if (fId != null && footerWords != null) {
                        add(ChatRow(fId, footerAt, Kind.Ended(footerEnd, words = footerWords)))
                    } else if (close != null && finalAnswer == null && end.says) {
                        add(ChatRow(close.id, close.at, Kind.Ended(end)))
                    }
                    turn.clear()
                    return
                }

                val work = mutableListOf<ChatItem>()
                fun endWork() {
                    val first = work.firstOrNull() ?: return
                    add(ChatRow("work.${first.id}", first.at, Kind.Work(work.toList(), ms = 0)))
                    work.clear()
                }
                turn.forEachIndexed { index, item ->
                    val body = item.body
                    when {
                        index == answer -> {
                            endWork()
                            answerRow(item, null)?.let { add(it) }
                        }

                        body is ChatBody.Text -> {
                            if (body.live || index == turn.lastIndex) {
                                endWork()
                                add(ChatRow(item.id, item.at, Kind.Answer(body.text, body.live)))
                            } else if (body.text.isNotEmpty()) {
                                work += item
                            }
                        }

                        body is ChatBody.Reasoning -> {
                            if (body.text.isNotEmpty()) {
                                if (body.live) {
                                    endWork()
                                    add(ChatRow(item.id, item.at, Kind.Reasoning(body.text, true)))
                                } else {
                                    work += item
                                }
                            }
                        }

                        body is ChatBody.Tool -> work += item

                        else -> {
                            endWork()
                            val kind = when (body) {
                                is ChatBody.CanvasFile -> Kind.CanvasFile(body.key, body.name)
                                is ChatBody.Sources -> Kind.Sources(body.sources)
                                is ChatBody.Pictures -> Kind.Pictures(body.pictures, body.text)
                                else -> return@forEachIndexed
                            }
                            add(ChatRow(item.id, item.at, kind))
                        }
                    }
                }
                endWork()
                turn.clear()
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

        private fun answerRow(item: ChatItem, end: End?): ChatRow? = when (val body = item.body) {
            is ChatBody.Text -> ChatRow(item.id, item.at, Kind.Answer(body.text, body.live && end == null, end))

            is ChatBody.Tool -> {
                val plan = (body.tool.detail as? ChatToolDetail.Plan)?.text.orEmpty()
                if (plan.isEmpty()) {
                    null
                } else {
                    ChatRow(item.id, item.at, Kind.Plan(plan, body.tool.state.isOpen && end == null, end))
                }
            }

            else -> null
        }
    }
}

private val ChatItem.answers: Boolean
    get() = when (val body = body) {
        is ChatBody.Text -> true
        is ChatBody.Tool -> body.tool.detail is ChatToolDetail.Plan && body.tool.state != ChatToolState.ASKING
        else -> false
    }

val List<ChatItem>.tools: List<ChatTool> get() = mapNotNull { (it.body as? ChatBody.Tool)?.tool }
