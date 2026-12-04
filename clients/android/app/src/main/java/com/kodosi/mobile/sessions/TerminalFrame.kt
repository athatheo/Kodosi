package com.kodosi.mobile.sessions

import com.kodosi.mobile.ui.LinkPolicy
import java.nio.ByteBuffer

class TerminalFrame internal constructor(
    val cols: Int,
    val rows: Int,
    val cursor: Cursor,
    val foreground: Int,
    val background: Int,
    val cursorColor: Int,
    val mouseTracking: Boolean,
    internal val placementGeneration: Long,
    val images: List<TerminalImage>,
    private val lines: Array<Line>
) {
    enum class CursorStyle { BAR, BLOCK, UNDERLINE, HOLLOW }

    data class Cursor(
        val column: Int,
        val row: Int,
        val visible: Boolean,
        val style: CursorStyle,
        val wideTail: Boolean
    )

    object Style {
        const val BOLD = 1 shl 0
        const val ITALIC = 1 shl 1
        const val UNDERLINE = 1 shl 2
        const val STRIKETHROUGH = 1 shl 3
        const val OVERLINE = 1 shl 4
        const val REVERSED = 1 shl 15
    }

    internal class Line(val cols: Int) {
        val foregrounds = IntArray(cols)
        val backgrounds = IntArray(cols)
        val styles = IntArray(cols)
        val texts = arrayOfNulls<String>(cols)
        var flags = 0
        var version = 0L
    }

    internal fun line(row: Int): Line = lines[row]

    fun version(row: Int): Long = lines[row].version

    fun foreground(column: Int, row: Int): Int = lines[row].foregrounds[column]

    fun background(column: Int, row: Int): Int = lines[row].backgrounds[column]

    fun style(column: Int, row: Int): Int = lines[row].styles[column] and 0x7FFF

    fun reversed(column: Int, row: Int): Boolean = lines[row].styles[column] and Style.REVERSED != 0

    fun width(column: Int, row: Int): Int = lines[row].styles[column] ushr 16

    fun text(column: Int, row: Int): String? = lines[row].texts[column]

    private fun wraps(row: Int) = lines[row].flags and TerminalFrames.WRAPS != 0

    private fun continues(row: Int) = lines[row].flags and TerminalFrames.CONTINUES != 0

    fun link(column: Int, row: Int): String? {
        if (column !in 0 until cols || row !in 0 until rows) return null
        var first = row
        while (first > 0 && wraps(first - 1)) first--
        var last = row
        while (last + 1 < rows && wraps(last)) last++
        val line = StringBuilder()
        var offset = 0
        var previous = 0
        for (y in first..last) {
            for (x in 0 until cols) {
                val cellWidth = width(x, y)
                if (x == column && y == row) {
                    offset = if (cellWidth == 0 && x > 0 && width(x - 1, y) == 2) previous else line.length
                }
                if (cellWidth != 0) {
                    previous = line.length
                    line.append(text(x, y) ?: " ")
                }
            }
        }
        return LinkPolicy.inText(line).firstOrNull {
            offset in it.range &&
                !(it.range.first == 0 && continues(first)) &&
                !(wraps(last) && (it.range.last + 1..line.lastIndex).none { at -> line[at].isWhitespace() })
        }?.address
    }
}

// A row that did not change keeps its cells from the frame before, and a row that changed takes the cells of a row that
// only older frames held, so a frame stays whole until the read after the next one.
internal class TerminalFrames {
    private val free = ArrayList<TerminalFrame.Line>()
    private var version = 0L
    private val codepoints = IntArray(GLYPHS)
    private val glyphs = arrayOfNulls<String>(GLYPHS)
    private val bytes = ByteArray(255)

    // Returns null when the buffer leaves out a row that the frame before does not have.
    fun read(buffer: ByteBuffer, previous: TerminalFrame?, images: List<TerminalImage>): TerminalFrame? {
        val cols = buffer.getShort(0).toInt() and 0xFFFF
        val rows = buffer.getShort(2).toInt() and 0xFFFF
        val earlier = previous?.takeIf { it.cols == cols && it.rows == rows }
        val lines = arrayOfNulls<TerminalFrame.Line>(rows)
        var at = HEADER_BYTES
        for (row in 0 until rows) {
            val flags = buffer.get(at++).toInt()
            if (flags and CHANGED == 0) {
                lines[row] = earlier?.line(row) ?: return abandon(lines)
                continue
            }
            val line = take(cols)
            line.flags = flags
            line.version = ++version
            at = cells(buffer, at, line)
            lines[row] = line
        }
        if (previous != null) {
            for (row in 0 until previous.rows) {
                val line = previous.line(row)
                if (earlier == null || lines[row] !== line) free += line
            }
        }
        return TerminalFrame(
            cols = cols,
            rows = rows,
            cursor = TerminalFrame.Cursor(
                column = buffer.getShort(4).toInt() and 0xFFFF,
                row = buffer.getShort(6).toInt() and 0xFFFF,
                visible = buffer.get(8).toInt() != 0,
                style = TerminalFrame.CursorStyle.entries.getOrElse(buffer.get(9).toInt()) {
                    TerminalFrame.CursorStyle.BLOCK
                },
                wideTail = buffer.get(11).toInt() != 0
            ),
            foreground = buffer.getInt(12),
            background = buffer.getInt(16),
            cursorColor = buffer.getInt(20),
            mouseTracking = buffer.get(10).toInt() != 0,
            placementGeneration = buffer.getLong(PLACEMENT_GENERATION_AT),
            images = images,
            lines = lines.requireNoNulls()
        )
    }

    private fun abandon(lines: Array<TerminalFrame.Line?>): TerminalFrame? {
        lines.forEach { it?.let(free::add) }
        return null
    }

    private fun take(cols: Int): TerminalFrame.Line {
        while (free.isNotEmpty()) {
            val line = free.removeAt(free.lastIndex)
            if (line.cols == cols) return line
        }
        return TerminalFrame.Line(cols)
    }

    private fun cells(buffer: ByteBuffer, start: Int, line: TerminalFrame.Line): Int {
        var at = start
        for (column in 0 until line.cols) {
            line.foregrounds[column] = buffer.getInt(at)
            line.backgrounds[column] = buffer.getInt(at + 4)
            val width = buffer.get(at + 10).toInt() and 0xFF
            line.styles[column] = (buffer.getShort(at + 8).toInt() and 0xFFFF) or (width shl 16)
            val length = buffer.get(at + 11).toInt() and 0xFF
            at += CELL_BYTES
            line.texts[column] = if (length == 0) null else text(buffer, at, length)
            at += length
        }
        return at
    }

    // Terminals repeat a few glyphs beyond ASCII, such as box drawing, so those keep one string each.
    private fun text(buffer: ByteBuffer, at: Int, length: Int): String {
        val lead = buffer.get(at).toInt() and 0xFF
        if (lead < 0x80 && length == 1) return ascii[lead]
        val single = when {
            lead >= 0xF0 -> 4
            lead >= 0xE0 -> 3
            lead >= 0xC0 -> 2
            else -> 0
        }
        if (single == length) {
            var codepoint = lead and (0x7F shr length)
            for (next in 1 until length) codepoint = (codepoint shl 6) or (buffer.get(at + next).toInt() and 0x3F)
            if (Character.isValidCodePoint(codepoint)) {
                val slot = (codepoint * GOLDEN) ushr (Int.SIZE_BITS - GLYPH_BITS)
                glyphs[slot]?.takeIf { codepoints[slot] == codepoint }?.let { return it }
                return String(Character.toChars(codepoint)).also {
                    codepoints[slot] = codepoint
                    glyphs[slot] = it
                }
            }
        }
        buffer.position(at)
        buffer.get(bytes, 0, length)
        return bytes.decodeToString(0, length)
    }

    companion object {
        const val WRAPS = 1
        const val CONTINUES = 2
        const val CHANGED = 4
        const val HEADER_BYTES = 32
        const val CELL_BYTES = 12
        const val PLACEMENT_GENERATION_AT = 24
        private const val GLYPH_BITS = 9
        private const val GLYPHS = 1 shl GLYPH_BITS
        private const val GOLDEN = -0x61c88647
        private val ascii = Array(128) { it.toChar().toString() }
    }
}
