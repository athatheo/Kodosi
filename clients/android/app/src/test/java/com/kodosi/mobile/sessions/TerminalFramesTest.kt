package com.kodosi.mobile.sessions

import java.nio.ByteBuffer
import java.nio.ByteOrder
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Test

class TerminalFramesTest {
    @Test
    fun aRowThatDidNotChangeKeepsItsCellsAndItsVersion() {
        val frames = TerminalFrames()
        val first = requireNotNull(frames.read(frame(0 to "top", 1 to "old"), null, emptyList()))
        val second = requireNotNull(frames.read(frame(1 to "new"), first, emptyList()))
        assertEquals(listOf("top", "new"), second.lines())
        assertEquals(first.version(0), second.version(0))
        assertNotEquals(first.version(1), second.version(1))
    }

    @Test
    fun aFrameStaysWholeWhileTheNextOneIsRead() {
        for (pattern in 0 until (1 shl 6)) {
            val frames = TerminalFrames()
            var shown = requireNotNull(frames.read(frame(0 to "a", 1 to "b"), null, emptyList()))
            var expected = listOf("a", "b")
            for (step in 0 until 6) {
                val row = (pattern shr step) and 1
                val next = requireNotNull(frames.read(frame(row to "$step"), shown, emptyList()))
                assertEquals(expected, shown.lines())
                expected = expected.toMutableList().apply { set(row, "$step") }
                assertEquals(expected, next.lines())
                shown = next
            }
        }
    }

    @Test
    fun aFrameThatLeavesOutRowsNeedsTheFrameBeforeIt() {
        assertNull(TerminalFrames().read(frame(1 to "only"), null, emptyList()))
    }

    @Test
    fun glyphsBeyondAsciiReadAsTheirText() {
        val glyphs = listOf("─", "é", "界", "👍", "e\u0301")
        val read =
            requireNotNull(TerminalFrames().read(frame(glyphs.size, 0 to glyphs, 1 to glyphs), null, emptyList()))
        assertEquals(glyphs, glyphs.indices.map { read.text(it, 0) })
        assertEquals(glyphs, glyphs.indices.map { read.text(it, 1) })
    }

    private fun TerminalFrame.lines() = (0 until rows).map { row ->
        (0 until cols).joinToString("") { text(it, row).orEmpty() }
    }

    private fun frame(vararg rows: Pair<Int, String>): ByteBuffer =
        frame(COLS, *rows.map { (row, words) -> row to words.map(Char::toString) }.toTypedArray())

    private fun frame(cols: Int, vararg changed: Pair<Int, List<String>>): ByteBuffer {
        val buffer = ByteBuffer.allocate(4096).order(ByteOrder.LITTLE_ENDIAN)
        buffer.putShort(cols.toShort()).putShort(ROWS.toShort())
        buffer.position(TerminalFrames.HEADER_BYTES)
        for (row in 0 until ROWS) {
            val glyphs = changed.firstOrNull { it.first == row }?.second
            if (glyphs == null) {
                buffer.put(0)
                continue
            }
            buffer.put(TerminalFrames.CHANGED.toByte())
            for (column in 0 until cols) {
                val bytes = glyphs.getOrNull(column)?.encodeToByteArray() ?: ByteArray(0)
                buffer.putInt(-1).putInt(0).putShort(0).put(1).put(bytes.size.toByte()).put(bytes)
            }
        }
        return buffer.apply { flip() }
    }

    private companion object {
        const val COLS = 3
        const val ROWS = 2
    }
}
