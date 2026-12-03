package com.kodosi.mobile

import android.app.Application
import com.kodosi.mobile.runtime.SentCommands
import com.kodosi.mobile.runtime.event
import com.kodosi.mobile.runtime.string
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.async
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.test.setMain
import kotlinx.serialization.json.JsonPrimitive
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

@OptIn(ExperimentalCoroutinesApi::class)
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], application = Application::class)
class AppModelTest {
    @Before
    fun mainDispatcher() = Dispatchers.setMain(UnconfinedTestDispatcher())

    @After
    fun resetDispatcher() = Dispatchers.resetMain()

    @Test
    fun theRuntimeHearsWhereThePersonIsAndWhereTheAppIsAfterEachReadyAndOnEachChange() {
        val sent = SentCommands()
        val model = AppModel(RuntimeEnvironment.getApplication())
        model.commands.transport = sent.sink.transport
        fun states(type: String) = sent.commands.filter { it.string("type") == type }.map { it.string("state") }

        model.present(true)
        assertEquals(emptyList<String>(), states("app.presence"))
        model.receive(event("system.ready", """"awaySeconds":180"""))
        assertEquals(listOf("app.presence", "app.lifecycle", "session.visible", "session.list"), sent.types)
        assertEquals(JsonPrimitive(true), sent.last("session.visible")["onScreen"])
        assertEquals(listOf("kodosi"), states("app.presence"))
        assertEquals(listOf("foreground"), states("app.lifecycle"))

        model.present(true)
        model.present(false)
        model.present(false)
        assertEquals(listOf("kodosi", "away"), states("app.presence"))
        assertEquals(listOf("foreground", "background"), states("app.lifecycle"))
        model.receive(event("system.ready", """"awaySeconds":180"""))
        assertEquals(listOf("kodosi", "away", "away"), states("app.presence"))
        assertEquals(listOf("foreground", "background", "background"), states("app.lifecycle"))
        model.present(true)
        assertEquals(listOf("kodosi", "away", "away", "kodosi"), states("app.presence"))
        assertEquals(listOf("foreground", "background", "background", "foreground"), states("app.lifecycle"))
    }

    @Test
    fun theNotebookOfThePhoneIsKnownWhateverTheSignInDoes() {
        val model = AppModel(RuntimeEnvironment.getApplication())
        model.commands.transport = SentCommands().sink.transport
        model.receive(event("auth.required", ""))
        model.receive(event("notes.state", """"notebook":1"""))
        assertEquals(1L, model.notes.notebook.value)

        model.receive(event("""{"type":"auth.finalizing","accountUserId":"ana","accountEpoch":1}"""))
        model.receive(event("""{"type":"notes.state","accountUserId":"ana","accountEpoch":1,"notebook":2}"""))
        assertEquals("the sign-in is not confirmed yet", 2L, model.notes.notebook.value)
        model.receive(
            event("""{"type":"auth.ready","accountUserId":"ana","accountEpoch":1,"userId":"ana","enrolled":true}""")
        )
        model.receive(event("""{"type":"auth.required","accountUserId":null,"accountEpoch":2,"reason":"signedOut"}"""))
        assertEquals(2L, model.notes.notebook.value)
        model.receive(event("""{"type":"notes.state","accountUserId":null,"accountEpoch":2}"""))
        assertEquals(null, model.notes.notebook.value)
    }

    @Test
    fun aNotificationFollowsOnlyYourOwnRestartOfItsSession() = runTest {
        val sent = SentCommands()
        val model = signedIn(sent)
        val opening = async(start = CoroutineStart.UNDISPATCHED) {
            model.resolve(AppModel.SessionTarget("ended", "ana"))
        }
        model.receive(
            snapshot(
                session("theirs", owner = false, restoredFrom = "ended"),
                session("again", restoredFrom = "ended")
            )
        )
        listed(model, sent)
        assertEquals("again", opening.await()?.id)
    }

    private fun signedIn(sent: SentCommands) = AppModel(RuntimeEnvironment.getApplication()).also { model ->
        model.commands.transport = sent.sink.transport
        model.receive(event("""{"type":"system.ready","accountUserId":"ana","accountEpoch":1}"""))
        model.receive(
            event("""{"type":"auth.ready","accountUserId":"ana","accountEpoch":1,"userId":"ana","enrolled":true}""")
        )
    }

    private fun snapshot(vararg entries: String) = entries.joinToString(",").let { sessions ->
        event("""{"type":"sessions.snapshot","accountUserId":"ana","accountEpoch":1,"sessions":[$sessions]}""")
    }

    private fun session(id: String, owner: Boolean = true, restoredFrom: String? = null) =
        """{"id":"$id","incarnationId":"1","name":"Review","kind":"remote","status":"running",
           "connectionState":"connecting","working":false,"isOwner":$owner,"hidden":false,
           "restoredFrom":${restoredFrom?.let { "\"$it\"" } ?: "null"}}"""

    private fun listed(model: AppModel, sent: SentCommands) {
        val request = sent.last("session.list").string("requestId")
        model.receive(
            event(
                """{"type":"session.result","accountUserId":"ana","accountEpoch":1,
                   "requestId":"$request","operation":"session.list"}"""
            )
        )
    }
}
