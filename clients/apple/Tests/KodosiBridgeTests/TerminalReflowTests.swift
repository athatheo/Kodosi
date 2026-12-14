import KodosiBridge
@testable import KodosiTerminalSessions
import Testing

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
