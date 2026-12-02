package com.kodosi.mobile.sessions

import kotlin.math.pow
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class PaperInkTest {
    @Test
    fun textStaysOnThePanelsGraysAndReadableOnEveryBackground() {
        val ink = PaperInk()
        val steps = 0..255 step 51
        val colors = steps.flatMap { r -> steps.flatMap { g -> steps.map { b -> rgb(r, g, b) } } }
        val texts = colors.map { ink.text(it, reversed = false) } + ink.text(0xA0FFFFFF.toInt(), reversed = false)
        val backgrounds = colors.map { ink.background(it, reversed = false) } + PaperInk.PAPER
        for (text in texts) {
            val level = text and 0xFF
            assertEquals(rgb(level, level, level), text)
            assertTrue("#${Integer.toHexString(text)} is lighter than #555", level in 0x11..0x55 && level % 0x11 == 0)
            for (background in backgrounds) assertTrue(contrast(text, background) >= 4.5)
        }
    }

    @Test
    fun darkAndLightDesignsBothTurnToInkAndReverseVideoStaysSolid() {
        val ink = PaperInk()
        assertEquals(PaperInk.INK, ink.text(rgb(255, 255, 255), reversed = false))
        assertEquals(PaperInk.INK, ink.text(rgb(0, 0, 0), reversed = false))
        assertEquals(rgb(0x55, 0x55, 0x55), ink.text(0xA0000000.toInt(), reversed = false))
        assertEquals(PaperInk.PAPER, ink.text(rgb(0x2A, 0x1D, 0x15), reversed = true))
        assertEquals(PaperInk.INK, ink.background(rgb(0x2A, 0x1D, 0x15), reversed = true))
        assertEquals(0, ink.background(0, reversed = false))
    }

    private fun rgb(r: Int, g: Int, b: Int): Int = (0xFF shl 24) or (r shl 16) or (g shl 8) or b

    private fun contrast(first: Int, second: Int): Double {
        fun luminance(color: Int): Double {
            fun linear(channel: Int): Double = (channel / 255.0).let {
                if (it <= 0.04045) it / 12.92 else ((it + 0.055) / 1.055).pow(2.4)
            }
            return 0.2126 * linear(color shr 16 and 0xFF) + 0.7152 * linear(color shr 8 and 0xFF) +
                0.0722 * linear(color and 0xFF)
        }
        val (light, dark) = listOf(luminance(first), luminance(second)).sortedDescending()
        return (light + 0.05) / (dark + 0.05)
    }
}
