package com.kodosi.mobile.sessions

import org.junit.Assert.assertEquals
import org.junit.Test

class AgentSettingsTest {
    private val running = AgentSettings(model = "gpt-6.1-sol", effort = "high", context = "long_context", fast = true)

    @Test
    fun aModelThatWaitsDropsTheEffortAndTheContextWindowOfTheRunningModel() {
        assertEquals(
            AgentSettings(model = "claude-opus-5.5", fast = true),
            running.applying(AgentSettings(model = "claude-opus-5.5"))
        )
        assertEquals(
            AgentSettings(model = "claude-opus-5.5", context = "default", fast = true),
            running.applying(AgentSettings(model = "claude-opus-5.5", context = "default"))
        )
    }

    @Test
    fun aContextWindowThatWaitsKeepsTheRunningModelAndItsEffort() {
        assertEquals(running.copy(context = "default"), running.applying(AgentSettings(context = "default")))
        assertEquals(running, running.applying(AgentSettings()))
    }
}
