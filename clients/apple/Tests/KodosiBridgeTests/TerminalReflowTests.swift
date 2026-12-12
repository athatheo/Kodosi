@testable import KodosiTerminalSessions
import Testing

@MainActor
@Test func `a terminal stays live for small changes and waits for its final grid on a large reflow`() async throws {
    let reflow = TerminalReflow()
    reflow.received(columns: 80, rows: 24)
    reflow.requested(columns: 81, rows: 24)
    #expect(!reflow.waiting)
    reflow.requested(columns: 160, rows: 24)
    reflow.received(columns: 80, rows: 25)
    #expect(reflow.waiting)
    reflow.received(columns: 160, rows: 24)
    reflow.requested(columns: 80, rows: 24)
    try await Task.sleep(for: .milliseconds(50))
    #expect(reflow.waiting)
    reflow.received(columns: 80, rows: 24)
    try await Task.sleep(for: .milliseconds(60))
    #expect(!reflow.waiting)
}

@MainActor
@Test func `a missing resize or lost authorization cannot cover the terminal indefinitely`() async throws {
    let reflow = TerminalReflow()
    reflow.received(columns: 80, rows: 24)
    reflow.requested(columns: 80, rows: 44)
    #expect(reflow.waiting)
    reflow.cancel()
    #expect(!reflow.waiting)
    reflow.requested(columns: 160, rows: 44)
    try await Task.sleep(for: .milliseconds(300))
    #expect(!reflow.waiting)
}
