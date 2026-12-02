package com.kodosi.mobile.sessions

import com.kodosi.mobile.ui.LinkPolicy
import java.nio.ByteBuffer

class TerminalFrame(
    val cols: Int,
    val rows: Int,
    val cursor: Cursor,
    val foreground: Int,
    val background: Int,
    val cursorColor: Int,
    val mouseTracking: Boolean,
    private val foregrounds: IntArray,
    private val backgrounds: IntArray,
    private val styles: IntArray,
    private val texts: Array<String?>,
    private val rowFlags: ByteArray = ByteArray(rows)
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

    private fun index(column: Int, row: Int) = row * cols + column

    fun foreground(column: Int, row: Int): Int = foregrounds[index(column, row)]

    // 0 means the terminal's default background color.
    fun background(column: Int, row: Int): Int = backgrounds[index(column, row)]

    fun style(column: Int, row: Int): Int = styles[index(column, row)] and 0x7FFF

    // Reverse video or selected text, which only e-paper tells apart from its colors.
    fun reversed(column: Int, row: Int): Boolean = styles[index(column, row)] and Style.REVERSED != 0

    // 2 for wide glyphs, 1 for narrow glyphs, 0 for the trailing cell of a wide glyph.
    fun width(column: Int, row: Int): Int = styles[index(column, row)] ushr 16

    fun text(column: Int, row: Int): String? = texts[index(column, row)]

    fun link(column: Int, row: Int): String? {
        if (column !in 0 until cols || row !in 0 until rows) return null
        var first = row
        while (first > 0 && rowFlags[first - 1].toInt() and 1 != 0) first--
        var last = row
        while (last + 1 < rows && rowFlags[last].toInt() and 1 != 0) last++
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
                !(it.range.first == 0 && rowFlags[first].toInt() and 2 != 0) &&
                !(
                    rowFlags[last].toInt() and 1 != 0 &&
                        (it.range.last + 1..line.lastIndex).none { at -> line[at].isWhitespace() }
                    )
        }?.address
    }

    companion object {
        private val ascii = Array(128) { it.toChar().toString() }

        fun read(buffer: ByteBuffer): TerminalFrame {
            val cols = buffer.getShort(0).toInt() and 0xFFFF
            val rows = buffer.getShort(2).toInt() and 0xFFFF
            val cursor = Cursor(
                column = buffer.getShort(4).toInt() and 0xFFFF,
                row = buffer.getShort(6).toInt() and 0xFFFF,
                visible = buffer.get(8).toInt() != 0,
                style = CursorStyle.entries.getOrElse(buffer.get(9).toInt()) { CursorStyle.BLOCK },
                wideTail = buffer.get(11).toInt() != 0
            )
            val count = cols * rows
            val foregrounds = IntArray(count)
            val backgrounds = IntArray(count)
            val styles = IntArray(count)
            val texts = arrayOfNulls<String>(count)
            val rowFlags = ByteArray(rows)
            var at = HEADER_BYTES
            val bytes = ByteArray(255)
            for (cell in 0 until count) {
                if (cell % cols == 0) rowFlags[cell / cols] = buffer.get(at++)
                foregrounds[cell] = buffer.getInt(at)
                backgrounds[cell] = buffer.getInt(at + 4)
                val width = buffer.get(at + 10).toInt() and 0xFF
                styles[cell] = (buffer.getShort(at + 8).toInt() and 0xFFFF) or (width shl 16)
                val length = buffer.get(at + 11).toInt() and 0xFF
                at += CELL_BYTES
                if (length == 1 && buffer.get(at) >= 0) {
                    texts[cell] = ascii[buffer.get(at).toInt()]
                } else if (length > 0) {
                    buffer.position(at)
                    buffer.get(bytes, 0, length)
                    texts[cell] = bytes.decodeToString(0, length)
                }
                at += length
            }
            return TerminalFrame(
                cols = cols,
                rows = rows,
                cursor = cursor,
                foreground = buffer.getInt(12),
                background = buffer.getInt(16),
                cursorColor = buffer.getInt(20),
                mouseTracking = buffer.get(10).toInt() != 0,
                foregrounds = foregrounds,
                backgrounds = backgrounds,
                styles = styles,
                texts = texts,
                rowFlags = rowFlags
            )
        }

        private const val HEADER_BYTES = 24
        private const val CELL_BYTES = 12
    }
}
