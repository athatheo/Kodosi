package com.kodosi.mobile.projects

import com.kodosi.mobile.runtime.SentCommands
import com.kodosi.mobile.runtime.event
import com.kodosi.mobile.runtime.flag
import com.kodosi.mobile.runtime.number
import com.kodosi.mobile.runtime.string
import org.junit.Assert.assertEquals
import org.junit.Test

class ProjectStoreTest {
    private val sent = SentCommands()
    private val store = ProjectStore(sent.sink)

    @Test
    fun aProjectChatMarkedUnreadWhileItShowsStaysUnreadUntilThePersonLooksAgain() {
        listed(unread = false)
        posted(1, 2)
        store.startReading(PROJECT)
        assertEquals(listOf(2L to true), seen())

        listed(unread = true)
        store.keepReading(PROJECT)
        posted(1, 2, 3)
        store.keepReading(PROJECT)
        assertEquals(listOf(2L to true, 3L to false), seen())

        store.stopReading(PROJECT)
        store.startReading(PROJECT)
        assertEquals(listOf(2L to true, 3L to false, 3L to true), seen())
    }

    private fun listed(unread: Boolean) {
        val project = """{"id":"$PROJECT","name":"Release","ownerUserId":"ana","unread":$unread}"""
        store.receive(event("projects.snapshot", """"projects":[$project],"invitations":[]"""))
    }

    private fun posted(vararg positions: Long) {
        val messages = positions.joinToString(",") {
            """{"id":"m$it","position":$it,"authorId":"bo","authorName":"Bo","text":"Hi","createdAt":""}"""
        }
        store.receive(event("project.snapshot", """"content":{"projectId":"$PROJECT","messages":[$messages]}"""))
    }

    private fun seen() = sent.commands.filter { it.string("type") == "project.seen" }
        .map { it.number("position") to it.flag("looking") }

    private companion object {
        const val PROJECT = "0192f5c4-7a3b-7c00-8000-000000000001"
    }
}
