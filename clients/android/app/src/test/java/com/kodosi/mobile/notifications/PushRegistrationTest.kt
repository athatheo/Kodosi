package com.kodosi.mobile.notifications

import com.kodosi.mobile.runtime.SentCommands
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

@OptIn(ExperimentalCoroutinesApi::class)
class PushRegistrationTest {
    private val sent = SentCommands().apply { sink.setAccount("ana", 1) }

    @Test
    fun anInstallationThatArrivesAfterSignOutCannotRegisterForTheNextAccount() = runTest {
        val installation = CompletableDeferred<String>()
        var unregistered = false
        val registration = PushRegistration(sent.sink, this, { installation.await() }, { unregistered = true })
        registration.update("ana", 1, true)
        runCurrent()
        sent.sink.setAccount(null, 2)
        val signedOut = registration.update(null, 2, false)
        installation.complete("old-installation")
        runCurrent()

        assertTrue(sent.commands.isEmpty())
        assertTrue(unregistered)
        assertTrue(registration.await(signedOut))
    }

    @Test
    fun turningNotificationsOffWaitsForAnInFlightRegistrationBeforeRemovingIt() = runTest {
        var unregistered = false
        val registration = PushRegistration(sent.sink, this, { "installation" }, { unregistered = true })
        registration.update("ana", 1, true)
        runCurrent()
        val disabled = registration.update("ana", 1, false)
        runCurrent()
        assertEquals(listOf("push.register"), sent.types)

        sent.reply("push.register")
        runCurrent()
        assertEquals(listOf("push.register", "push.unregister"), sent.types)
        sent.reply("push.unregister")
        runCurrent()
        assertTrue(unregistered)
        assertTrue(registration.await(disabled))
    }
}
