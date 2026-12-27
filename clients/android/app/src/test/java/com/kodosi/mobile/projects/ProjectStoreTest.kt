package com.kodosi.mobile.projects

import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import com.kodosi.mobile.chat.draft.UnsentWords
import com.kodosi.mobile.runtime.SentCommands
import com.kodosi.mobile.runtime.event
import com.kodosi.mobile.runtime.pieces
import com.kodosi.mobile.runtime.refusal
import com.kodosi.mobile.runtime.string
import com.kodosi.mobile.runtime.testDraftRule
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.runTest
import kotlinx.serialization.json.JsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class ProjectStoreTest {
    @Test
    fun leavingRetiresOldReadsEvenAfterRejoining() = runTest {
        val sent = SentCommands()
        val projects = ProjectStore(sent.sink, backgroundScope)
        val team = """{"id":"team","name":"Team","ownerUserId":"owner"}"""
        val joined = event("projects.snapshot", """"projects":[$team],"invitations":[]""")
        val history = """"content":{"projectId":"team","clearedPosition":8}"""
        projects.receive(joined)
        projects.receive(event("project.snapshot", history))
        projects.draft("team").words.setTextAndPlaceCursorAtEnd("Keep me")
        launch { projects.read("team", 9) }
        testScheduler.runCurrent()

        projects.receive(event("projects.snapshot", """"projects":[],"invitations":[]"""))
        projects.receive(event("project.snapshot", history))
        projects.receive(joined)
        projects.receive(event("project.earlier", history))
        sent.reply("project.act", "")
        testScheduler.runCurrent()
        assertNull(projects.state.value.snapshots["team"])
        assertEquals("Keep me", projects.draft("team").words.text.toString())
    }

    @Test
    fun aPurgeWhilePagingCannotSkipTheSurvivingMiddlePage() = runTest {
        val sent = SentCommands()
        val projects = ProjectStore(sent.sink, backgroundScope)
        fun page(position: Long, purge: Long, more: Boolean) = """
            "content":{"projectId":"team","lastMessagePurgeSequence":$purge,"hasOlder":$more,
            "messages":[{"id":"m$position","authorId":"a","authorName":"Jo","position":$position,
            "text":"Kept","createdAt":"2026-12-15T09:30:00Z"}]}
        """
        fun history() = projects.state.value.snapshots.getValue("team")
        projects.receive(event("project.snapshot", page(101, 0, true)))
        launch { projects.read("team", 101) }
        testScheduler.runCurrent()
        projects.receive(event("project.snapshot", page(201, 301, true)))
        // The reply was read after the purge, but at the old position.
        projects.receive(event("project.earlier", page(1, 301, false)))
        sent.reply("project.act", "")
        testScheduler.runCurrent()
        assertTrue(history().hasOlder)
        assertEquals(listOf(201L), history().messages.map { it.position })
        launch { projects.read("team", 201) }
        testScheduler.runCurrent()
        projects.receive(event("project.earlier", page(101, 301, true)))
        sent.reply("project.act", "")
        testScheduler.runCurrent()
        assertEquals(listOf(101L, 201L), history().messages.map { it.position })
    }

    @Test
    fun anEchoAndALateReplyCannotClearTheNextPost() = runTest {
        val sent = SentCommands()
        val projects = ProjectStore(sent.sink, backgroundScope)
        projects.reset("owner")
        val draft = projects.draft("team")
        draft.words.setTextAndPlaceCursorAtEnd("First")
        projects.post("team")
        val id = sent.last("project.act").string("requestId")
        assertTrue(draft.words.text.isEmpty())
        assertEquals(id, draft.pending?.id)
        draft.words.edit { append("Second") }
        val message = """
            {"id":"$id","position":1,"authorId":"owner","authorName":"Jo",
             "text":"First","createdAt":"2026-12-15T09:30:00Z"}
        """
        projects.receive(event("project.snapshot", """"content":{"projectId":"team","messages":[$message]}"""))
        assertNull(draft.pending)
        projects.post("team")
        sent.sink.receive(refusal(id, "project.act", "Late"))
        testScheduler.runCurrent()
        assertEquals("Second", draft.pending?.text)
        assertEquals(listOf("First"), projects.state.value.snapshots["team"]?.messages?.map { it.text })
    }

    @Test
    fun aLostAnswerPreservesBothDraftsAndAnAccountChangeKeepsNeither() = runTest {
        UnsentWords.rule = ::testDraftRule
        val sent = SentCommands()
        val projects = ProjectStore(sent.sink, backgroundScope)
        projects.reset("owner")
        fun kept() = (sent.last("draft.save")["draft"] as JsonObject).string("text")
        val draft = projects.draft("team")
        sent.reply("draft.read", """"draft":{"text":""}""")
        testScheduler.runCurrent()
        draft.words.setTextAndPlaceCursorAtEnd("First")
        projects.post("team")
        draft.words.edit { append("Next") }
        draft.unsent.now()
        assertEquals("the engine keeps the next words while the first are on their way", "Next", kept())
        sent.lose("project.act")
        testScheduler.runCurrent()
        assertEquals(pieces("First", "Next"), draft.words.text.toString())
        assertEquals(pieces("First", "Next"), kept())
        projects.reset("another")
        assertTrue(projects.draft("team").words.text.isEmpty())
    }
}
