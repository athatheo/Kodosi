package com.kodosi.mobile.sessions

import kotlin.math.abs
import kotlin.math.cbrt
import kotlin.math.pow
import kotlin.math.roundToInt

/**
 * A light terminal's colors for an e-paper display. Grays sit on the panel's 16 levels, text stays between #111 and
 * #555 so it holds in the fast black-and-white refresh modes, and no background is darker than a light shade, so
 * no slab of dark ghosts. Reverse video stays a solid ink fill with paper text. Colors are 0xAARRGGBB.
 */
internal class PaperInk {
    private val texts = HashMap<Int, Int>()
    private val backgrounds = HashMap<Int, Int>()

    /**
     * Text by its distance from mid-gray, since agents draw for their computer's theme: a dark design's white text
     * and a light design's black text both turn to ink, and mid-tones to a lighter gray. Faint text, which arrives
     * translucent, turns to the lightest gray that text takes.
     */
    fun text(color: Int, reversed: Boolean): Int = when {
        reversed -> PAPER

        color ushr 24 != 0xFF -> gray(LIGHTEST_TEXT)

        else -> remembered(texts, color) {
            val polarity = abs(lightness(it) - 50) / 50
            gray(LIGHTEST_TEXT - (polarity / INK_POLARITY * 4).roundToInt().coerceAtMost(4) * LEVEL)
        }
    }

    /** A cell's own background, where 0 leaves the terminal's paper. */
    fun background(color: Int, reversed: Boolean): Int = when {
        reversed -> INK

        color == 0 -> 0

        else -> remembered(backgrounds, color) {
            val channels = listOf(it shr 16 and 0xFF, it shr 8 and 0xFF, it and 0xFF)
            val lightness = lightness(it)
            when {
                lightness >= 95 && channels.max() - channels.min() <= 16 -> PAPER
                lightness >= 75 -> WASH
                else -> SHADE
            }
        }
    }

    private fun remembered(known: HashMap<Int, Int>, color: Int, map: (Int) -> Int): Int {
        if (known.size >= REMEMBERED) known.clear()
        return known.getOrPut(color) { map(color) }
    }

    companion object {
        const val PAPER = 0xFFFFFFFF.toInt()
        const val INK = 0xFF111111.toInt()
        private const val WASH = 0xFFEEEEEE.toInt()
        private const val SHADE = 0xFFDDDDDD.toInt()
        private const val LEVEL = 0x11
        private const val LIGHTEST_TEXT = 0x55

        // Text this far from mid-gray or farther turns to full ink.
        private const val INK_POLARITY = 0.75f
        private const val REMEMBERED = 4096

        private fun gray(level: Int): Int = (0xFF shl 24) or (level shl 16) or (level shl 8) or level

        // CIE L*, from 0 for black to 100 for white.
        private fun lightness(color: Int): Float {
            fun linear(channel: Int): Double {
                val value = channel / 255.0
                return if (value <= 0.04045) value / 12.92 else ((value + 0.055) / 1.055).pow(2.4)
            }
            val luminance = 0.2126 * linear(color shr 16 and 0xFF) + 0.7152 * linear(color shr 8 and 0xFF) +
                0.0722 * linear(color and 0xFF)
            val lightness = if (luminance > 216.0 / 24389) 116 * cbrt(luminance) - 16 else luminance * 24389 / 27
            return lightness.toFloat()
        }
    }
}
