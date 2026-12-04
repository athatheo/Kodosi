package com.kodosi.mobile.sessions

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.nio.ByteBuffer
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class TerminalKernelTest {
    @Test
    fun aCheckpointRendersAndAcceptsOnlyContiguousOutput() {
        TerminalKernel().use { kernel ->
            install(kernel)
            assertNotNull(kernel.frame(reader))
            assertEquals(
                TerminalKernel.OK,
                kernel.write(direct("\u001b[2J\u001b[H\u001b[31mhello".encodeToByteArray()), 7)
            )
            assertEquals(TerminalKernel.OK, kernel.resize(8, 3, 12, 8, 16))
            assertNotEquals(TerminalKernel.OK, kernel.write(direct("bad".encodeToByteArray()), 9))
            assertEquals(TerminalKernel.OK, kernel.write(direct("!".encodeToByteArray()), 8))
            val frame = requireNotNull(kernel.frame(reader))
            assertEquals("hello!", (0..5).joinToString("") { frame.text(it, 0).orEmpty() })
            assertEquals(12, frame.cols)
            assertEquals(3, frame.rows)
            assertNotEquals(frame.foreground, frame.foreground(0, 0))
        }
    }

    @Test
    fun aFrameReadsOnlyTheRowsThatChangedAndKeepsTheOthers() {
        TerminalKernel().use { kernel ->
            install(kernel)
            assertEquals(
                TerminalKernel.OK,
                kernel.write(direct("\u001b[2J\u001b[Htop\r\nbottom".encodeToByteArray()), 7)
            )
            val before = requireNotNull(kernel.frame(reader))
            assertEquals(TerminalKernel.OK, kernel.write(direct("!".encodeToByteArray()), 8))
            val after = requireNotNull(kernel.frame(reader))
            assertEquals(before.version(0), after.version(0))
            assertNotEquals(before.version(1), after.version(1))
            assertEquals("top", (0..2).joinToString("") { after.text(it, 0).orEmpty() })
            assertEquals("bottom!", (0..6).joinToString("") { after.text(it, 1).orEmpty() })
        }
    }

    @Test
    fun onlyTheReaderThatClaimedLastReadsFrames() {
        TerminalKernel().use { kernel ->
            install(kernel)
            val shown = requireNotNull(kernel.frame(reader))
            val next = Any()
            assertSame(shown, kernel.claim(next))
            assertEquals(TerminalKernel.OK, kernel.write(direct("\u001b[2J\u001b[Hlater".encodeToByteArray()), 7))
            assertNull(kernel.frame(reader))
            val later = requireNotNull(kernel.frame(next))
            assertEquals("later", (0..4).joinToString("") { later.text(it, 0).orEmpty() })
        }
    }

    @Test
    fun pasteUsesTheProgramsBracketedPasteMode() {
        TerminalKernel().use { kernel ->
            install(kernel)
            assertEquals(TerminalKernel.OK, kernel.write(direct("\u001b[?2004h".encodeToByteArray()), 7))
            assertArrayEquals("\u001b[200~hello\u001b[201~".encodeToByteArray(), kernel.encodePaste("hello"))
        }
    }

    @Test
    fun synchronizedOutputHoldsTheLastFrameUntilTheUpdateEnds() {
        TerminalKernel().use { kernel ->
            install(kernel)
            assertEquals(TerminalKernel.OK, kernel.write(direct("\u001b[2J\u001b[Hbefore".encodeToByteArray()), 7))
            val before = requireNotNull(kernel.frame(reader, holding = true))
            assertEquals(
                TerminalKernel.OK,
                kernel.write(direct("\u001b[?2026h\u001b[2J\u001b[Hafter".encodeToByteArray()), 8)
            )
            assertTrue(kernel.heldFor() >= 0)
            assertSame(before, kernel.frame(reader, holding = true))
            assertEquals(TerminalKernel.OK, kernel.write(direct("\u001b[?2026l".encodeToByteArray()), 9))
            assertEquals(-1L, kernel.heldFor())
            val after = requireNotNull(kernel.frame(reader, holding = true))
            assertEquals("after", (0..4).joinToString("") { after.text(it, 0).orEmpty() })
        }
    }

    private val reader = Any()

    private fun install(kernel: TerminalKernel) {
        val assets = InstrumentationRegistry.getInstrumentation().context.assets
        val checkpoint = assets.open("visual-checkpoint.snapshot").use { it.readBytes() }
        assertEquals(TerminalKernel.OK, kernel.install(direct(checkpoint), 7, 2, 8, false))
        kernel.claim(reader)
    }

    private fun direct(bytes: ByteArray): ByteBuffer = ByteBuffer.allocateDirect(bytes.size).put(bytes).apply { flip() }
}
