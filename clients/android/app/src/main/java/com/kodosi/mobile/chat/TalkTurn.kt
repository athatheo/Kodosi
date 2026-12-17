package com.kodosi.mobile.chat

internal class TalkTurn(now: Long, private val requireFinal: Boolean = false) {
    sealed interface Step {
        data object Wait : Step

        data class Send(val message: String) : Step

        data object End : Step
    }

    var words = HeardWords()
        private set

    var quietSince: Long? = null
        private set

    var sendAsked: Long? = null
        private set

    private var sendAnswers = false
    private val voice = TalkVoice()
    private var lastWord = now
    private var holding = false

    fun hearing(heard: String, now: Long, holding: Boolean): Step = heard(words.hearing(heard), now, holding)

    fun settling(heard: String, now: Long, holding: Boolean): Step =
        heard(words.settling(heard, requireFinal), now, holding)

    fun stopping(now: Long, holding: Boolean): Step = heard(words.stopping(), now, holding)

    fun sound(decibels: Double, now: Long) {
        if (voice.hears(decibels, now) && !words.isEmpty) quietSince = now
    }

    fun askToSend(now: Long, holding: Boolean): Step {
        hold(holding, now)
        if (words.isEmpty || sendAsked != null) return Step.Wait
        sendAsked = now
        sendAnswers = holding
        return deliverIfSettled(now)
    }

    fun tick(now: Long, holding: Boolean): Step {
        hold(holding, now)
        val quiet = quietSince
        if (quiet != null && !holding && sendAsked == null && !words.isEmpty && now - quiet >= PAUSE_MILLIS) {
            sendAsked = now
            sendAnswers = false
        }
        val step = deliverIfSettled(now)
        return if (step == Step.Wait && now - lastWord >= IDLE_MILLIS) Step.End else step
    }

    fun takeUnsent(): String {
        quietSince = null
        sendAsked = null
        return take()
    }

    private fun hold(holding: Boolean, now: Long) {
        if (holding && sendAsked != null && !sendAnswers) sendAsked = null
        if (this.holding && !holding && quietSince != null) quietSince = now
        this.holding = holding
    }

    private fun heard(next: HeardWords, now: Long, holding: Boolean): Step {
        hold(holding, now)
        if (next.spoken != words.spoken) {
            quietSince = now
            lastWord = now
        }
        words = next
        return deliverIfSettled(now)
    }

    private fun deliverIfSettled(now: Long): Step {
        val asked = sendAsked ?: return Step.Wait
        if (words.tentative.isNotEmpty() && now - asked < SETTLE_MILLIS) return Step.Wait
        if (requireFinal && words.tentative.isNotEmpty()) return Step.End
        sendAsked = null
        if (words.isEmpty) return Step.Wait
        quietSince = null
        lastWord = now
        return Step.Send(take())
    }

    private fun take(): String {
        val message = words.message.trim()
        words = words.sent()
        return message
    }

    companion object {
        const val PAUSE_MILLIS = 6_000L

        const val IDLE_MILLIS = 120_000L

        private const val SETTLE_MILLIS = 2_000L
    }
}
