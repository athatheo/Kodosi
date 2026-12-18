import Foundation
@testable import KodosiBridge
@testable import KodosiTerminalSessions
import Synchronization
import Testing

@Test func `a late connect result cannot remove a replacement or fail an accepted subscription`() {
    let registry = TerminalSubscriptionRegistry()
    let failures = Mutex<[String]>([])
    func install(_ generation: UInt64) {
        let connection = TerminalSubscriptionRegistry.Connection(
            subscriptionId: "view", subscriptionGeneration: generation,
            onData: { _ in }, onControl: { _ in }, onCheckpoint: { _, _, _, _ in 0 },
            onConnectionFailure: { message in failures.withLock { $0.append(message) } },
        )
        #expect(registry.install(connection, sessionId: "terminal"))
    }
    func complete(_ generation: UInt64, _ failure: String?) {
        registry.complete(sessionId: "terminal", subscriptionId: "view", subscriptionGeneration: generation, failure: failure)
    }

    install(1)
    install(2)
    complete(1, "stale")
    complete(2, nil)
    complete(2, "late")
    #expect(registry.contains(sessionId: "terminal", subscriptionId: "view", subscriptionGeneration: 2))
    install(3)
    complete(3, "offline")
    complete(3, "again")
    #expect(failures.withLock { $0 } == ["offline"])
    #expect(!registry.contains(sessionId: "terminal", subscriptionId: "view", subscriptionGeneration: 3))
}

@Test func `only a checkpoint for the attached surface admits input`() {
    let token = TerminalConnectionToken()
    token.setInputAllowed(true, by: UUID())
    #expect(!token.canSendInput)
    #expect(token.attach(1) == .connect)
    #expect(token.attach(2) == .refresh)
    #expect(!token.restored(1))
    #expect(!token.canSendInput)
    #expect(token.restored(2))
    #expect(token.canSendInput)
    #expect(token.attach(3) == .refresh)
    #expect(!token.canSendInput)
    token.deactivate()
    #expect(!token.restored(3))
    #expect(!token.canSendInput)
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
