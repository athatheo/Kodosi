import KodosiBridge
@testable import KodosiTerminalSessions
import Testing

@MainActor
@Test func `a terminal stays live for small changes and waits for its final grid on a large reflow`() throws {
    let reflow = TerminalReflow()
    let start = ContinuousClock.now
    reflow.received(columns: 80, rows: 24, at: start)
    reflow.requested(columns: 81, rows: 24, at: start)
    #expect(!reflow.waiting)
    reflow.requested(columns: 160, rows: 24, at: start)
    let limit = try #require(reflow.revealAt)
    reflow.received(columns: 80, rows: 25, at: start)
    #expect(reflow.revealAt == limit)
    reflow.received(columns: 160, rows: 24, at: start)
    let firstDraw = try #require(reflow.revealAt)
    #expect(firstDraw < limit)
    reflow.requested(columns: 80, rows: 24, at: start)
    reflow.revealIfDue(at: firstDraw)
    #expect(reflow.waiting)
    reflow.received(columns: 80, rows: 24, at: firstDraw)
    let finalDraw = try #require(reflow.revealAt)
    #expect(finalDraw <= limit)
    reflow.revealIfDue(at: finalDraw)
    #expect(!reflow.waiting)
}

@MainActor
@Test func `a slow drag cannot extend the cover or hide the terminal again after timeout`() throws {
    let reflow = TerminalReflow()
    let start = ContinuousClock.now
    reflow.received(columns: 80, rows: 24, at: start)
    reflow.requested(columns: 160, rows: 44, at: start)
    let limit = try #require(reflow.revealAt)
    reflow.requested(columns: 161, rows: 44, at: limit - .milliseconds(1))
    reflow.revealIfDue(at: limit)
    #expect(!reflow.waiting)
    reflow.requested(columns: 162, rows: 44, at: limit)
    #expect(!reflow.waiting)
    reflow.received(columns: 162, rows: 44, at: limit)
    reflow.requested(columns: 80, rows: 24, at: limit)
    #expect(reflow.waiting)
    reflow.cancel()
    #expect(!reflow.waiting)
}

@MainActor
@Test func `a late acknowledgement or rejection cannot replace the newest terminal size`() {
    let delivery = ResizeDeliveryState()
    func request(_ columns: UInt16) -> TerminalResizeIdentity {
        TerminalResizeIdentity(
            requestId: UUIDv7.generate(), expectedRuntimeIncarnationId: "runtime", subscriptionId: "subscription",
            subscriptionGeneration: 1, surfaceGeneration: 1, cols: columns, rows: 30,
            widthPixels: UInt32(columns) * 8, heightPixels: 480, cellWidthPixels: 8, cellHeightPixels: 16,
        )
    }
    let first = request(120)
    let latest = request(160)
    #expect(delivery.begin(first))
    #expect(delivery.begin(latest))
    #expect(!delivery.reject(first))
    #expect(delivery.apply(latest))
    #expect(!delivery.apply(first))
    #expect(!delivery.begin(request(160)))
    let smaller = request(120)
    #expect(delivery.begin(smaller))
    #expect(delivery.reject(smaller))
    #expect(delivery.begin(request(120)))
}
