import KodosiBridge
import Testing

@Test func `a change that waits shows in the agent's settings, and a new model starts with its own effort and context window`() {
    let running = AgentSettings(model: "gpt-6.1-sol", effort: "high", context: "long_context", fast: true)

    #expect(running.applying(AgentSettings(context: "default")) == AgentSettings(model: "gpt-6.1-sol", effort: "high", context: "default", fast: true))
    #expect(running.applying(AgentSettings(model: "claude-opus-5.5")) == AgentSettings(model: "claude-opus-5.5", fast: true))
    #expect(running.applying(AgentSettings(model: "claude-opus-5.5", context: "long_context")) == AgentSettings(model: "claude-opus-5.5", context: "long_context", fast: true))
}

@Test func `a listed model takes exactly its efforts, and the agent's own choice of model takes every effort`() {
    let models = AgentModels(
        models: [AgentModel(id: "gpt-5.5", label: "GPT-5.5", efforts: ["low", "high"]), AgentModel(id: "claude-haiku", label: "Haiku", efforts: [])],
        efforts: ["low", "medium", "high"].map { AgentOption(id: $0) },
    )

    #expect(models.efforts(for: "gpt-5.5").map(\.id) == ["low", "high"])
    #expect(models.efforts(for: "claude-haiku").isEmpty)
    #expect(models.efforts(for: nil).map(\.id) == ["low", "medium", "high"])
    #expect(models.efforts(for: "typed-by-hand").map(\.id) == ["low", "medium", "high"])
}
