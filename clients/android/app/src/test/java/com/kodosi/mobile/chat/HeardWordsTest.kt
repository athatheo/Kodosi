package com.kodosi.mobile.chat

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Test

class HeardWordsTest {
    @Test
    fun wordsThatLeftWhileTentativeStayOutOfTheNextMessage() {
        val sent = HeardWords().settling("Fix the").hearing("login").hearing("login test").sent()

        val finished = sent.hearing("login test and then").settling("login test.").hearing("Then run it")
        assertEquals("Then run it", finished.message)

        val stopped = sent.stopping().settling("Then run it.")
        assertEquals("Then run it.", stopped.message)
    }

    @Test
    fun settlingWordsWithoutChangingThemKeepsThePauseAndTheNextMessageStartsAtItsFirstWord() {
        val heard = HeardWords().hearing("fix the login test")
        val settled = heard.settling("Fix the login test.")

        assertNotEquals(HeardWords().spoken, heard.spoken)
        assertEquals(heard.spoken, settled.spoken)
        assertEquals("Fix the login test.", settled.message)
        assertEquals("Then run the tests again.", settled.sent().settling(". Then run the tests again.").message)
        assertEquals("¿Y los tests?", settled.sent().settling(" ¿Y los tests?").message)
    }

    @Test
    fun speechThatTheRecognizerSettlesAsPunctuationAloneKeepsTheWordsThatItHeard() {
        val words = HeardWords().hearing("Then run the tests again").settling(".....")

        assertEquals("Then run the tests again", words.message)
    }
}
