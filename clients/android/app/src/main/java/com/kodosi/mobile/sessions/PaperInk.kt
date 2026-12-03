package com.kodosi.mobile.sessions

import kotlin.math.abs
import kotlin.math.cbrt
import kotlin.math.pow
import kotlin.math.roundToInt

internal class PaperInk {
    private val texts = HashMap<Int, Int>()
    private val backgrounds = HashMap<Int, Int>()

    fun text(color: Int, reversed: Boolean): Int = when {
        reversed -> PAPER

        color ushr 24 != 0xFF -> gray(LIGHTEST_TEXT)

        else -> remembered(texts, color) {
            val polarity = abs(lightness(it) - 50) / 50
            gray(LIGHTEST_TEXT - (polarity / INK_POLARITY * 4).roundToInt().coerceAtMost(4) * LEVEL)
        }
    }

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

        private const val INK_POLARITY = 0.75f
        private const val REMEMBERED = 4096

        private fun gray(level: Int): Int = (0xFF shl 24) or (level shl 16) or (level shl 8) or level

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
