package com.kodosi.mobile.chat

internal data class HeardWords(
    val settled: String = "",
    val tentative: String = "",
    private val segmentSent: Boolean = false
) {
    val message: String get() = joinedWords(settled, tentative)

    val isEmpty: Boolean get() = message.isBlank()

    val spoken: String get() = spokenOf(message)

    fun hearing(words: String): HeardWords = if (segmentSent) this else copy(tentative = opening(words))

    fun settling(words: String, requireFinal: Boolean = false): HeardWords {
        if (segmentSent) return copy(tentative = "", segmentSent = false)
        val heard = opening(words).takeIf { spokenOf(it).isNotEmpty() } ?: if (requireFinal) "" else tentative
        return copy(settled = joinedWords(settled, heard), tentative = "")
    }

    fun stopping(): HeardWords = if (segmentSent) copy(segmentSent = false) else settling(tentative)

    fun sent(): HeardWords = HeardWords(segmentSent = segmentSent || tentative.isNotEmpty())

    private fun opening(words: String): String {
        val trimmed = words.trim()
        if (settled.isNotEmpty()) return trimmed
        return trimmed.trimStart { it.isWhitespace() || it.code.isClosingPunctuation() }
    }
}

private fun spokenOf(words: String): String = buildString {
    words.lowercase().codePoints().forEach { if (Character.isLetterOrDigit(it)) appendCodePoint(it) }
}

internal fun joinedWords(before: String, after: String): String {
    if (before.isEmpty()) return after
    if (after.isEmpty()) return before
    val last = before.codePointBefore(before.length)
    val first = after.codePointAt(0)
    val close = Character.isWhitespace(last) || Character.isWhitespace(first) || first.isClosingPunctuation() ||
        last.writesWithoutSpaces() || first.writesWithoutSpaces()
    return if (close) before + after else "$before $after"
}

private fun Int.writesWithoutSpaces(): Boolean = this in 0x3000..0x30FF || this in 0x31F0..0x31FF ||
    this in 0x3400..0x4DBF || this in 0x4E00..0x9FFF || this in 0xF900..0xFAFF || this in 0xFF00..0xFFEF ||
    this in 0x20000..0x2FA1F

private fun Int.isClosingPunctuation(): Boolean = when (Character.getType(this).toByte()) {
    Character.CONNECTOR_PUNCTUATION, Character.DASH_PUNCTUATION, Character.END_PUNCTUATION,
    Character.FINAL_QUOTE_PUNCTUATION -> true

    Character.OTHER_PUNCTUATION -> this != '¿'.code && this != '¡'.code

    else -> false
}
