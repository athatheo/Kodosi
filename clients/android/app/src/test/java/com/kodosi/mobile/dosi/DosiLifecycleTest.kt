package com.kodosi.mobile.dosi

import android.app.Application
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.account.AccountState
import com.kodosi.mobile.account.Device
import com.kodosi.mobile.runtime.SentCommands
import com.kodosi.mobile.runtime.event
import com.kodosi.mobile.runtime.string
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class)
class DosiLifecycleTest {
    @Test
    fun confirmingAWithdrawalRemovesTheFirstMessageButKeepsTheFollowingOne() = runTest {
        val dosi = DosiStore(SentCommands().sink, backgroundScope)
        val first = """{"id":"a","turn":"first","body":{"kind":"person","text":"Stop"}}"""
        val second = """{"id":"b","turn":"second","body":{"kind":"person","text":"Keep"}}"""
        val pending = """{"item":"a","computer":{"device":"mac","name":"Mac"},"cancellation":"Pending"}"""
        fun show(items: String, asks: String) {
            val snapshot = """{"state":"idle","shared":true,"items":[$items],"asks":[$asks],"earlier":false}"""
            dosi.receive(event("dosi.snapshot", """"dosi":$snapshot"""))
        }
        show("$first,$second", pending)
        assertEquals("Pending", dosi.state.value.snapshot?.asks?.first()?.string("cancellation"))
        show(second, "")
        assertEquals(listOf("b"), dosi.state.value.items.map { it.id })
    }

    @Test
    fun aLiveCorrectionCanShortenAnAnswerWithoutRollingBackAnotherRow() = runTest {
        val dosi = DosiStore(SentCommands().sink, backgroundScope)
        fun item(id: String, text: String) =
            """{"id":"$id","turn":"t","body":{"kind":"text","text":"$text","live":true}}"""

        fun say(id: String, text: String) = dosi.receive(event("dosi.item", """"item":${item(id, text)}"""))

        say("a", "One")
        say("a", "One more")
        say("b", "Two")
        assertEquals("One more", dosi.writing("a")?.text)
        say("a", "One")
        assertEquals("One", dosi.writing("a")?.text)
        say("b", "Two more")
        val snapshot = """{"state":"working","shared":true,"items":[${item("a", "One")},${item("b", "Tw")}]}"""
        dosi.receive(event("dosi.snapshot", """"dosi":$snapshot"""))
        assertEquals("Tw", dosi.writing("b")?.text)
    }

    @Test
    fun aShortcutSurvivesColdStartupAndWaitingForKeysButCannotCrossAnAccount() {
        val app = AppModel(RuntimeEnvironment.getApplication())
        val sent = SentCommands()
        app.commands.transport = sent.sink.transport
        fun deliver(type: String, fields: String) {
            app.receive(event("""{"type":"$type","accountUserId":"owner","accountEpoch":1,$fields}"""))
        }

        app.wantTalk()
        app.receive(event("system.ready", ""))
        deliver("auth.ready", """"userId":"owner","enrolled":true""")
        deliver(
            "devices.list",
            """"selfDeviceId":"phone","localDeviceEnrolled":true,"devices":[{"deviceId":"mac","label":"Studio"}]"""
        )
        deliver("devices.hosts", """"deviceIds":["mac"]""")
        deliver("dosi.snapshot", """"dosi":{"state":"connecting","shared":true,"syncProblem":"Waiting for keys"}""")
        assertTrue(app.talkWanted.value)
        assertEquals("Waiting for keys", app.dosi.state.value.snapshot?.syncProblem)
        app.dosi.draft.words.edit { append("hi") }
        app.dosi.submit(app.account.state.value)
        assertEquals("hi", app.dosi.draft.words.text.toString())
        assertFalse("dosi.send" in sent.types)
        assertNull(app.dosi.state.value.talkComputer(app.account.state.value))

        deliver("dosi.snapshot", """"dosi":{"state":"idle","shared":true}""")
        assertNull(app.dosi.state.value.snapshot?.syncProblem)
        assertEquals("mac", app.dosi.state.value.talkComputer(app.account.state.value)?.device)
        repeat(2) { app.dosi.submit(app.account.state.value) }
        assertEquals(1, sent.types.count { it == "dosi.send" })
        assertEquals("owner", sent.last("dosi.send").string("accountUserId"))
        assertEquals("mac", sent.last("dosi.send").string("device"))

        app.receive(
            event("""{"type":"auth.ready","accountUserId":"next","accountEpoch":2,"userId":"next","enrolled":true}""")
        )
        assertFalse(app.talkWanted.value)
        assertNull(app.dosi.state.value.snapshot)
        assertTrue(app.dosi.draft.words.text.isEmpty())
        app.wantTalk()
        app.receive(event("""{"type":"auth.required","accountUserId":null,"accountEpoch":3}"""))
        assertFalse(app.talkWanted.value)
    }

    @Test
    fun aCallNeedsALiveComputerToStartAndTrustToContinue() {
        val mac = DosiComputer("mac", "Studio")
        val account = AccountState(
            userId = "owner",
            localDeviceEnrolled = true,
            selfDeviceId = "phone",
            onlineHosts = setOf("mac", "other", "phone", "recovery"),
            devices = listOf(
                Device("mac", "Studio"),
                Device("other", "Office"),
                Device("phone", "Phone"),
                Device("recovery", "Key", recoveryKey = true)
            )
        )
        val ready = DosiSnapshot(state = "idle", shared = true, last = mac)
        for (selected in listOf(null, "mac")) {
            val state = DosiState(snapshot = ready, device = selected)
            assertEquals(mac, state.talkComputer(account))
            for (offline in listOf(account.copy(online = false), account.copy(onlineHosts = setOf("other")))) {
                assertNull(state.talkComputer(offline))
                assertEquals(mac, state.computer(offline))
                assertTrue(state.mayContinueTalk(offline, mac))
            }
            for (lost in listOf(
                account.copy(devices = account.devices.drop(1)),
                account.copy(localDeviceEnrolled = false),
                account.copy(selfDeviceId = "mac"),
                account.copy(devices = listOf(Device("mac", "Key", recoveryKey = true)))
            )) {
                assertFalse(state.mayContinueTalk(lost, mac))
                assertTrue(state.talkComputer(lost)?.device != mac.device)
                if (selected != null && lost.otherDevice(selected) == null) {
                    assertNull(state.computer(lost))
                }
            }
            for (phase in listOf("connecting", "off", "unavailable")) {
                val disconnected = state.copy(snapshot = ready.copy(state = phase))
                assertNull(disconnected.talkComputer(account))
                assertFalse(disconnected.mayContinueTalk(account, mac))
            }
        }
    }
}
