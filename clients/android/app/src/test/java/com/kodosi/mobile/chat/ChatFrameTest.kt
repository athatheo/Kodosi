package com.kodosi.mobile.chat

import com.kodosi.mobile.canvas.CanvasStore
import com.kodosi.mobile.runtime.RuntimeJson
import com.kodosi.mobile.runtime.SentCommands
import com.kodosi.mobile.runtime.TestWords
import org.junit.Assert.assertEquals
import org.junit.Test

class ChatFrameTest {
    @Test
    fun aStaleApprovalCannotAnswerAChangedPlanAfterReconnecting() {
        val chat = CanvasStore(SentCommands().sink, TestWords).chat("session")
        fun show(plan: String) {
            chat.receive(
                """{"snapshot":{"revision":1,"state":"asking","facts":{},"items":[],"asks":[
                    {"id":"plan","body":{"kind":"plan","text":"$plan","choices":["go"]}}
                ]}}""".encodeToByteArray()
            )
        }
        show("Read the report")
        val earlier = requireNotNull(chat.view.value.question)
        show("Publish the report")
        chat.answer(earlier, ChatAnswer.Plan(PlanChoice.GO))
        assertEquals(AskBody.Plan("Publish the report", listOf(PlanChoice.GO)), chat.view.value.question?.body)
    }

    @Test
    fun streamedReasoningAndAnswerKeepTheirOwnTextAndPositionAmongResults() {
        val snapshot = RuntimeJson.decodeFromString<ChatFrame>(
            """{"snapshot":{"revision":1,"state":"working","facts":{},"items":[
                {"id":"r","at":1,"body":{"kind":"reasoning","text":"One","live":true}},
                {"id":"f","at":2,"body":{"kind":"canvasFile","key":"/shown/report.md","name":"report.md"}},
                {"id":"a","at":3,"body":{"kind":"text","text":"An","live":true}},
                {"id":"s","at":4,"body":{"kind":"sources","sources":[{"label":"Docs","url":"https://example.org/"}]}}
            ]}}"""
        ).snapshot!!
        val update = RuntimeJson.decodeFromString<ChatFrame>(
            """{"update":{"revision":2,"changes":[
                {"change":"text","id":"r","text":" thought"},{"change":"text","id":"a","text":" answer"},
                {"change":"state","state":"idle"}
            ]}}"""
        ).update!!
        val received = snapshot.applying(update)
        val rows = ChatRow.rows(received.items, live = false)
        assertEquals(listOf("work.r", "a", "f", "s", "foot.a"), rows.map { it.id })
        val trail = rows[0].kind as ChatRow.Kind.Work
        assertEquals(listOf("r"), trail.items.map { it.id })
        assertEquals("An answer", (rows[1].kind as ChatRow.Kind.Answer).text)
        assertEquals(ChatRow.Kind.CanvasFile("/shown/report.md", "report.md"), rows[2].kind)
        assertEquals("https://example.org/", (rows[3].kind as ChatRow.Kind.Sources).sources.single().url)
        assertEquals("An answer", (rows[4].kind as ChatRow.Kind.Ended).words)
        assertEquals(listOf("r"), rows[0].matchTargets("thought"))
        assertEquals(listOf("s"), rows[3].matchTargets("example.org"))
    }
}
