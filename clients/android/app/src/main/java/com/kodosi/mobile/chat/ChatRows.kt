package com.kodosi.mobile.chat

/**
 * The chat as a person reads it: text the agent writes during a turn appears as its own message,
 * and each run of steps between those messages folds into a single row.
 */
data class ChatRow(val id: String, val at: Long, val kind: Kind) {
    sealed interface Kind {
        data class Person(
            val text: String,
            val by: ChatPerson?,
            val mentions: List<ChatMention>,
            val handoff: ChatMention?,
            val pictures: List<ChatPicture>,
            val files: List<ChatFile>
        ) : Kind

        /** [end] is on the last words of a turn that ended: its keys and its end show under them. */
        data class Answer(val text: String, val live: Boolean, val end: End? = null) : Kind

        data class Plan(val text: String, val live: Boolean, val end: End? = null) : Kind

        /** A turn's calls between two of the agent's messages, as far as they have come. */
        data class Work(val items: List<ChatItem>) : Kind

        /** Pictures that the agent made or showed, with what it said that they show. */
        data class Pictures(val pictures: List<ChatPicture>, val text: String) : Kind

        /** The end of a turn that left no words. */
        data class Ended(val end: End) : Kind

        data class Note(val note: ChatNote) : Kind
    }

    /** How a turn ended and how long it took. */
    data class End(val how: TurnEnd = TurnEnd.DONE, val ms: Long = 0) {
        /** The turn stopped, failed or took long, which its row says in words. */
        val says: Boolean get() = how != TurnEnd.DONE || ms >= LONG_TURN_MS
    }

    companion object {
        const val LONG_TURN_MS = 30_000L

        fun rows(items: List<ChatItem>, live: Boolean): List<ChatRow> = buildList {
            val turn = mutableListOf<ChatItem>()

            /** [close] is the item that ended the turn, when one did. */
            fun fold(ended: Boolean, close: ChatItem? = null, end: End = End()) {
                val answer = when {
                    ended -> turn.indexOfLast { it.answers }.takeIf { it >= 0 }
                    turn.lastOrNull()?.answers == true -> turn.lastIndex
                    else -> null
                }
                var closed = false
                val work = mutableListOf<ChatItem>()
                fun endWork() {
                    val first = work.firstOrNull() ?: return
                    add(ChatRow("work.${first.id}", first.at, Kind.Work(work.toList())))
                    work.clear()
                }
                turn.forEachIndexed { index, item ->
                    val body = item.body
                    when {
                        index == answer -> {
                            endWork()
                            answerRow(item, end.takeIf { ended })?.let { row ->
                                add(row)
                                closed = ended
                            }
                        }

                        body is ChatBody.Text -> {
                            endWork()
                            add(ChatRow(item.id, item.at, Kind.Answer(body.text, false)))
                        }

                        body is ChatBody.Pictures -> {
                            endWork()
                            add(ChatRow(item.id, item.at, Kind.Pictures(body.pictures, body.text)))
                        }

                        else -> work += item
                    }
                }
                endWork()
                turn.clear()
                if (close != null && !closed && end.says) add(ChatRow(close.id, close.at, Kind.Ended(end)))
            }
            for (item in items) {
                when (val body = item.body) {
                    is ChatBody.Person -> {
                        fold(ended = true)
                        add(
                            ChatRow(
                                item.id,
                                item.at,
                                Kind.Person(body.text, body.by, body.mentions, body.handoff, body.pictures, body.files)
                            )
                        )
                    }

                    is ChatBody.Text, is ChatBody.Tool, is ChatBody.Pictures -> turn += item

                    is ChatBody.Turn -> fold(ended = true, close = item, end = End(body.end, body.ms))

                    is ChatBody.Note -> {
                        fold(ended = true)
                        add(ChatRow(item.id, item.at, Kind.Note(body.note)))
                    }
                }
            }
            fold(ended = !live)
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

// A plan awaiting approval is shown in ChatAskCard, so only treat it as the turn's answer once
// it is no longer asking.
private val ChatItem.answers: Boolean
    get() = when (val body = body) {
        is ChatBody.Text -> true
        is ChatBody.Tool -> body.tool.detail is ChatToolDetail.Plan && body.tool.state != ChatToolState.ASKING
        else -> false
    }

val List<ChatItem>.tools: List<ChatTool> get() = mapNotNull { (it.body as? ChatBody.Tool)?.tool }
