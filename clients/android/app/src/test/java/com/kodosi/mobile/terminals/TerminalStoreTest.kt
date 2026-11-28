package com.kodosi.mobile.terminals

import com.kodosi.mobile.runtime.RuntimeEvent
import com.kodosi.mobile.runtime.SentCommands
import com.kodosi.mobile.runtime.string
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class TerminalStoreTest {
    private val sent = SentCommands()
    private val store = TerminalStore(sent.sink)

    @Test
    fun streamsOnlyTheTerminalThatShows() {
        store.watch("a", shown = true)
        store.watch("a", shown = true)
        store.watch("b", shown = false)
        store.watch("a", shown = false)

        val visible = sent.commands.filter { it.string("type") == "session.visible" }
        assertEquals(2, visible.size)
        assertEquals(JsonArray(listOf(JsonPrimitive("a"))), visible[0]["sessionIds"])
        assertEquals(JsonArray(emptyList()), visible[1]["sessionIds"])
        assertEquals(JsonPrimitive(false), visible[1]["watching"])
    }

    @Test
    fun remembersChatAndTerminalFaceAcrossRestartAndRemoteRestart() {
        var saved: String? = null
        fun snapshot(vararg sessions: JsonObject) = RuntimeEvent(
            type = "sessions.snapshot",
            accountUserId = "ana",
            accountEpoch = 1L,
            payload = JsonObject(
                mapOf(
                    "type" to JsonPrimitive("sessions.snapshot"),
                    "sessions" to JsonArray(sessions.toList())
                )
            )
        )

        fun terminal(id: String, face: String?, restoredFrom: String? = null): JsonObject = JsonObject(
            buildMap {
                put("id", JsonPrimitive(id))
                put("incarnationId", JsonPrimitive("$id-1"))
                put("kind", JsonPrimitive("remote"))
                put("name", JsonPrimitive(id))
                put("ownerUserId", JsonPrimitive("ana"))
                put("hostDeviceId", JsonPrimitive("mini"))
                put("isOwner", JsonPrimitive(true))
                put("status", JsonPrimitive("running"))
                put("working", JsonPrimitive(false))
                put("attention", JsonPrimitive(false))
                put("hidden", JsonPrimitive(false))
                put("connectionState", JsonPrimitive("connected"))
                put("sharedWith", JsonArray(emptyList()))
                if (face != null) put("face", JsonPrimitive(face))
                if (restoredFrom != null) put("restoredFrom", JsonPrimitive(restoredFrom))
            }
        )

        val first = TerminalStore(sent.sink, { saved }, { saved = it })
        first.receive(snapshot(terminal("t1", "terminal"), terminal("t2", "chat")))
        first.pick(TerminalFace.CHAT, "t1", TerminalFace.TERMINAL)
        first.pick(TerminalFace.TERMINAL, "t2", TerminalFace.CHAT)

        val reopened = TerminalStore(sent.sink, { saved }, { saved = it })
        reopened.receive(snapshot())
        reopened.receive(
            snapshot(
                terminal("t1-next", null, restoredFrom = "t1"),
                terminal("t2-next", "chat", restoredFrom = "t2")
            )
        )
        assertEquals(TerminalFace.CHAT, reopened.session("t1-next")?.shownFace(reopened.faces.value["t1-next"]))
        assertEquals(TerminalFace.TERMINAL, reopened.session("t2-next")?.shownFace(reopened.faces.value["t2-next"]))

        reopened.receive(
            snapshot(
                terminal("t1-next", "terminal", restoredFrom = "t1"),
                terminal("t2-next", "terminal", restoredFrom = "t2")
            )
        )
        assertEquals(TerminalFace.CHAT, reopened.session("t1-next")?.shownFace(reopened.faces.value["t1-next"]))
        assertNull(reopened.faces.value["t2-next"])
    }
}
