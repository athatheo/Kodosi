package com.kodosi.mobile.dosi

import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.ui.text.TextRange
import com.kodosi.mobile.chat.ChatMentionMatch
import com.kodosi.mobile.sessions.RuntimeSession
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

@RunWith(RobolectricTestRunner::class)
class DosiMentionTest {
    @Test
    fun pickingAVisibleAgentReplacesOnlyTheMentionBeforeTheCaret() {
        val agent = RuntimeSession(
            id = "shared", incarnationId = "current", kind = RuntimeSession.Kind.REMOTE, name = "Helper",
            program = "claude", hostName = "Studio", status = RuntimeSession.Status.RUNNING,
            connectionState = RuntimeSession.Connection.CONNECTED, isWorking = false
        )
        val catalog = listOf(
            agent,
            agent.copy(hidden = true),
            agent.copy(dosi = true),
            agent.copy(program = null),
            agent.copy(stopped = true),
            agent.copy(status = RuntimeSession.Status.OFFLINE),
            agent.copy(connectionState = RuntimeSession.Connection.BLOCKED)
        )
        val draft = TextFieldState("Ask @he about @later", TextRange(7))
        val query = ChatMentionMatch.query(draft.text, draft.selection.end)!!
        val only = ChatMentionMatch.peers(catalog.mapNotNull(RuntimeSession::dosiMention), query).single()
        ChatMentionMatch.complete(draft, only)
        assertEquals("Ask @Helper about @later", draft.text.toString())
        assertEquals(TextRange(12), draft.selection)
    }
}
