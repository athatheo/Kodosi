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
    fun fileReceiptsRequireAnUnambiguousFileOnTheSameComputer() {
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
        val state = DosiState(canvases = listOf(owner))
        val target = DosiCanvasTarget("private", first.key, "Report")
        assertEquals(target, state.canvasShowing(shown))
        assertNull(state.canvasShowing(receipt("ambiguous", "Report")))
        assertNull(state.canvasShowing(receipt("same-basename", "report.md")))
        val unique = state.copy(canvases = listOf(owner.copy(canvas = Canvas(listOf(first)))))
        assertEquals(target, unique.canvasShowing(receipt("unique-basename", "report.md")))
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
}
