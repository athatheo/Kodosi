import KodosiBridge
import Testing

@Test func `a change that waits shows in the agent's settings, and a new model starts with its own effort and context window`() {
    let running = AgentSettings(model: "opus", effort: "high", context: "1m", fast: true)

    #expect(running.applying(AgentSettings(context: "default")) == AgentSettings(model: "opus", effort: "high", context: "default", fast: true))
    #expect(running.applying(AgentSettings(model: "sonnet")) == AgentSettings(model: "sonnet", fast: true))
    #expect(running.applying(AgentSettings(model: "sonnet", context: "1m")) == AgentSettings(model: "sonnet", context: "1m", fast: true))
}

@Test func `a live change of the context window asks the runtime for the window alone`() {
    #expect(AgentSettings(context: "1m").json == .object(["context": .string("1m")]))
}
