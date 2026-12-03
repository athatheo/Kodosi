package com.kodosi.mobile.sessions

import com.kodosi.mobile.runtime.SentCommands
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.async
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

@OptIn(ExperimentalCoroutinesApi::class)
class LauncherTest {
    private val sent = SentCommands()
    private val launcher = Launcher(sent.sink, "mac")

    @Test
    fun aStartTakesTheSavedContextWindowOnlyWhereItsModelListsIt() = runTest {
        load("""{"agent":"copilot","model":"claude-opus-5.5","context":"long_context"}""")
        assertEquals(JsonPrimitive("long_context"), start()["context"])

        load("""{"agent":"copilot","model":"claude-opus-5.5"}""")
        assertEquals(JsonPrimitive(""), start()["context"])

        load("""{"agent":"copilot","model":"gpt-6","context":"long_context"}""")
        assertEquals(JsonPrimitive(""), start()["context"])
    }

    @Test
    fun choosingTheViewForEveryAgentShowsAtOnceOnAgentsWithAChatAndEndsTheQuestion() = runTest {
        load("""{"agent":"copilot"}""")
        assertTrue(launcher.state.value.asksForView)
        assertEquals(emptySet<Boolean>(), launcher.state.value.views)
        assertFalse(launcher.state.value.copy(agent = "antigravity").asksForView)

        val choosing = async(start = CoroutineStart.UNDISPATCHED) { launcher.chooseView(true) }
        val change = sent.last("provider.choose").getValue("change").jsonObject
        assertEquals(JsonPrimitive("view"), change["type"])
        assertEquals(JsonPrimitive(true), change["chat"])
        assertTrue(launcher.state.value.pick?.chat == true)
        assertFalse(launcher.state.value.asksForView)
        assertEquals(setOf(true), launcher.state.value.views)
        val chosen = choice("""{"agent":"copilot","chat":true}""", viewChosen = true)
        sent.reply("provider.choose", """"result":$chosen""")
        choosing.await()
    }

    @Test
    fun aStartInTheChatThatKeepsNothingSavesNoViewAndAsksAgain() = runTest {
        load("""{"agent":"copilot"}""")

        assertEquals(JsonPrimitive(true), start(chat = true)["chat"])
        assertTrue("provider.choose" !in sent.types)
        assertTrue(launcher.state.value.asksForView)
    }

    @Test
    fun aModelTakesOnlyTheEffortsThatItListsAndNoModelTakesEveryEffort() = runTest {
        load("""{"agent":"copilot","model":"gpt-6","effort":"high"}""")
        assertEquals(emptyList<String>(), launcher.state.value.levels)
        assertEquals(JsonPrimitive(""), start()["effort"])

        load("""{"agent":"copilot","model":"claude-opus-5.5","effort":"high"}""")
        assertEquals(listOf("high"), launcher.state.value.levels)
        assertEquals(JsonPrimitive("high"), start()["effort"])

        load("""{"agent":"copilot","effort":"low"}""")
        assertEquals(listOf("low", "high"), launcher.state.value.levels)
        assertEquals(JsonPrimitive("low"), start()["effort"])
    }

    private suspend fun TestScope.load(pick: String) {
        val loading = async(start = CoroutineStart.UNDISPATCHED) { launcher.refresh() }
        sent.reply("provider.agents", """"result":{"agents":[$COPILOT,$ANTIGRAVITY],"choice":${choice(pick)}}""")
        runCurrent()
        val models = """"result":{"models":$MODELS,"efforts":$EFFORTS,"choice":${choice(pick)}}"""
        sent.reply("provider.agentModels", models)
        loading.await()
    }

    private suspend fun TestScope.start(chat: Boolean? = null): JsonObject {
        val starting = async(start = CoroutineStart.UNDISPATCHED) { launcher.start("~/kodosi", "", null, chat) }
        sent.reply("session.create", """"sessionId":"session"""")
        starting.await()
        return sent.last("session.create").getValue("agent").jsonObject
    }

    private fun choice(pick: String, viewChosen: Boolean = false) =
        """{"agent":"copilot","picks":[$pick,{"agent":"antigravity"}],"viewChosen":$viewChosen}"""

    private companion object {
        const val COPILOT = """{"agent":"copilot","program":"copilot","installed":true,"accounts":[{"name":"copilot"}],
            "permissions":["ask"],"outputs":[],"defaultPermissions":"ask","defaultOutput":"standard","chat":true}"""
        const val ANTIGRAVITY = """{"agent":"antigravity","program":"agy","installed":true,"accounts":[{"name":"agy"}],
            "permissions":["ask"],"outputs":[],"defaultPermissions":"ask","defaultOutput":"standard","chat":false}"""
        const val MODELS = """[
            {"id":"claude-opus-5.5","label":"Claude Opus 5.5","argument":"claude-opus-5.5","efforts":["high"],
             "contexts":[{"id":"default","label":"200K","costsMore":false},
                         {"id":"long_context","label":"1M","costsMore":true}]},
            {"id":"gpt-6","label":"GPT-6","argument":"gpt-6","efforts":[],"contexts":[]}]"""
        const val EFFORTS = """[{"id":"low","argument":"--effort low"},{"id":"high","argument":"--effort high"}]"""
    }
}
