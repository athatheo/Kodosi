package com.kodosi.mobile.sessions

import com.kodosi.mobile.runtime.SentCommands
import com.kodosi.mobile.runtime.string
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Test

@OptIn(ExperimentalCoroutinesApi::class)
class LauncherTest {
    @Test
    fun aLatePollCannotEraseAnUpdateButAFreshPollCanDiscoverARestart() = runTest {
        val sent = SentCommands()
        val launcher = Launcher(sent.sink, "desktop")
        val poll = "provider.agentTasks"
        fun running(agent: String, revision: Int) =
            """"result":{"revision":$revision,"tasks":[{"agent":"$agent","kind":"update","status":"running"}]}"""

        backgroundScope.launch { launcher.watchTasks() }
        runCurrent()
        launch { launcher.updateAgent("codex") }
        runCurrent()
        sent.reply("provider.updateAgent", running("codex", 8))
        runCurrent()
        sent.reply(poll, """"result":{"revision":0,"tasks":[]}""")
        runCurrent()
        assertEquals(setOf("codex"), launcher.state.value.tasks.keys)
        assertEquals("8", sent.last(poll).string("after"))

        launch { launcher.installAgent("copilot") }
        runCurrent()
        sent.reply(poll, running("claude", 1))
        runCurrent()
        assertEquals(setOf("claude"), launcher.state.value.tasks.keys)
        assertEquals("1", sent.last(poll).string("after"))

        sent.reply("provider.installAgent", running("copilot", 9))
        runCurrent()
        assertEquals(setOf("claude"), launcher.state.value.tasks.keys)
    }
}
