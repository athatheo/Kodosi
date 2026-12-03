package com.kodosi.mobile.chat

internal class TalkVoice {
    private var floor: Double? = null
    private var lastSound: Long? = null

    fun hears(decibels: Double, atMillis: Long): Boolean {
        val elapsed = lastSound?.let { (atMillis - it) / 1000.0 } ?: 0.0
        lastSound = atMillis
        val steady = floor
        if (steady == null) {
            floor = decibels
            return false
        }
        floor = minOf(decibels, steady + RISE * elapsed)
        return decibels > maxOf(steady, QUIETEST) + MARGIN
    }

    private companion object {
        const val RISE = 3.0
        const val MARGIN = 12.0
        const val QUIETEST = -60.0
    }
}
