package com.kodosi.mobile.dosi

import com.kodosi.mobile.canvas.Canvas
import com.kodosi.mobile.canvas.CanvasItem
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.sessions.RuntimeSession
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class DosiCanvasTest {
    @Test
    fun fileReceiptsDoNotSwitchComputerOrGuessBetweenFilesWithTheSameName() {
        val first = CanvasItem("/one/report.md", "Report", "text", revision = 1, bytes = 1, changed = 1)
        val second = first.copy(key = "/two/report.md")
        val owner = RuntimeSession(
            id = "private", incarnationId = "current", kind = RuntimeSession.Kind.REMOTE, name = "Dosi",
            hostName = "Studio", isOwner = true, status = RuntimeSession.Status.RUNNING,
            connectionState = RuntimeSession.Connection.CONNECTED, isWorking = false, dosi = true,
            canvas = Canvas(listOf(first, second))
        )
        fun receipt(id: String, path: String, status: String = "done") = DosiItem(
            id,
            "turn",
            fields(
                "kind" to "tool",
                "status" to status,
                "action" to "show",
                "target" to fields("kind" to "file", "value" to path)
            ),
            "Studio"
        )
        val shown = receipt("first", first.key)
        val state = DosiState(items = listOf(shown, receipt("repeat", first.key)), canvases = listOf(owner))
        val row = state.rows().single()
        assertEquals(DosiCanvasTarget("private", first.key, "Report"), row.shown)
        assertNull(state.canvasShowing(receipt("ambiguous", "Report")))
        assertNull(state.canvasShowing(receipt("same-basename", "report.md")))
        val unique = state.copy(canvases = listOf(owner.copy(canvas = Canvas(listOf(first)))))
        assertEquals(row.shown, unique.canvasShowing(receipt("unique-basename", "report.md")))
        val nested =
            CanvasItem(
                "/work/dosi/notes/overnight.html",
                "overnight.html",
                "page",
                revision = 1,
                bytes = 1,
                changed = 1
            )
        val withFolder = owner.copy(workingDir = "/work/dosi", canvas = Canvas(listOf(nested)))
        assertEquals(
            DosiCanvasTarget("private", nested.key, "overnight.html"),
            state.copy(canvases = listOf(withFolder)).canvasShowing(receipt("relative-subdir", "notes/overnight.html"))
        )
        assertNull(state.copy(canvases = listOf(withFolder)).canvasShowing(receipt("traversal", "../overnight.html")))
        assertNull(state.canvasShowing(receipt("wrong-directory", "/three/report.md")))
        assertNull(state.canvasShowing(receipt("failed", first.key, "failed")))
        assertNull(state.canvasShowing(shown.copy(computer = "Laptop")))
        assertNull(state.copy(canvases = listOf(owner.copy(isOwner = false))).canvasShowing(shown))
        assertNull(state.copy(canvases = listOf(owner.copy(dosi = false))).canvasShowing(shown))
        val missing = owner.copy(canvas = Canvas(listOf(first.copy(missing = true))))
        assertNull(state.copy(canvases = listOf(missing)).canvasShowing(shown))
    }

    @Test
    fun settledTurnFoldsWorkAboveAnswerAndKeepsCanvasFilesAboveFooter() {
        val report = CanvasItem("/tmp/summary.md", "summary.md", "text", revision = 1, bytes = 10, changed = 1)
        val owner = RuntimeSession(
            id = "dosi-canvas", incarnationId = "cur", kind = RuntimeSession.Kind.REMOTE, name = "Dosi",
            hostName = "Studio", isOwner = true, status = RuntimeSession.Status.RUNNING,
            connectionState = RuntimeSession.Connection.CONNECTED, isWorking = false, dosi = true,
            canvas = Canvas(listOf(report))
        )
        val items = listOf(
            DosiItem(
                "r1",
                "t1",
                fields("kind" to "reasoning", "text" to "Check staging", "live" to false),
                "Studio",
                1000L
            ),
            DosiItem(
                "s1",
                "t1",
                fields(
                    "kind" to "tool",
                    "action" to "edit",
                    "target" to fields("kind" to "file", "value" to "MEMORY.md"),
                    "text" to "Prefer monotonic clocks",
                    "status" to "done"
                ),
                "Studio",
                1500L
            ),
            DosiItem(
                "q1",
                "t1",
                fields(
                    "kind" to "question",
                    "question" to "Ship now?",
                    "options" to listOf("Yes"),
                    "answer" to listOf("Yes")
                ),
                "Studio",
                2000L
            ),
            DosiItem(
                "f1",
                "t1",
                fields(
                    "kind" to "tool",
                    "action" to "show",
                    "status" to "done",
                    "target" to fields("kind" to "file", "value" to "/tmp/summary.md"),
                    "output" to "shown on canvas"
                ),
                "Studio",
                2500L
            ),
            DosiItem("a1", "t1", fields("kind" to "text", "text" to "All clear.", "live" to false), "Studio", 3000L),
            DosiItem(
                "q2",
                "t1",
                fields(
                    "kind" to "question",
                    "question" to "Restart worker?",
                    "options" to listOf("Now"),
                    "answer" to null
                ),
                "Studio",
                3500L
            )
        )
        val rows = DosiState(items = items, canvases = listOf(owner)).rows()
        assertEquals(
            listOf(DosiRow.Kind.WORK, DosiRow.Kind.ITEM, DosiRow.Kind.FILE, DosiRow.Kind.FOOTER, DosiRow.Kind.ITEM),
            rows.map {
                it.kind
            }
        )
        assertEquals(listOf("r1", "s1", "q1"), rows[0].items.map { it.id })
        assertEquals("a1", rows[1].items.single().id)
        assertEquals("summary.md", rows[2].shown?.fileName)
        assertEquals("All clear.", rows[3].footerText)
        assertEquals("q2", rows[4].items.single().id)
        assertEquals(listOf("s1"), rows[0].matchTargets("monotonic clocks"))
        assertEquals(listOf("q1"), rows[0].matchTargets("Ship now"))
    }
}
