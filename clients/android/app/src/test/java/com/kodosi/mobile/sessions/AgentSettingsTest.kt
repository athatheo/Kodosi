package com.kodosi.mobile.sessions

import org.junit.Assert.assertEquals
import org.junit.Test

class AgentSettingsTest {
    private val running = AgentSettings(model = "opus", effort = "high", context = "1m", fast = true)

    @Test
    fun aModelThatWaitsDropsTheEffortAndTheContextWindowOfTheRunningModel() {
        assertEquals(AgentSettings(model = "sonnet", fast = true), running.applying(AgentSettings(model = "sonnet")))
        assertEquals(
            AgentSettings(model = "sonnet", context = "default", fast = true),
            running.applying(AgentSettings(model = "sonnet", context = "default"))
        )
    }

    @Test
    fun aContextWindowThatWaitsKeepsTheRunningModelAndItsEffort() {
        assertEquals(running.copy(context = "default"), running.applying(AgentSettings(context = "default")))
        assertEquals(running, running.applying(AgentSettings()))
    }
}
