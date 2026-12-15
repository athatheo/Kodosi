import Foundation
import KodosiBridge
import KodosiDesign
@testable import KodosiDesktopCore
import Testing
import UserNotifications

private final class NotificationDriver: DesktopNotificationDriving, @unchecked Sendable {
    private let lock = NSLock()
    private var requests: [UNNotificationRequest] = []
    private var removed: [String] = []
    private var completions: [@Sendable (any Error?) -> Void] = []
    private var authorization: (@Sendable (UNAuthorizationStatus) -> Void)?
    private var questions = 0
    private let answer = AsyncStream<Bool>.makeStream()
    let delaysDelivery: Bool
    let delaysAuthorization: Bool

    init(delaysDelivery: Bool = false, delaysAuthorization: Bool = false) {
        self.delaysDelivery = delaysDelivery
        self.delaysAuthorization = delaysAuthorization
    }

    var posted: [UNNotificationRequest] {
        lock.withLock { requests }
    }

    var withdrawn: [String] {
        lock.withLock { removed }
    }

    var prompts: Int {
        lock.withLock { questions }
    }

    func getAuthorizationStatus(_ completion: @escaping @Sendable (UNAuthorizationStatus) -> Void) {
        if delaysAuthorization {
            lock.withLock { authorization = completion }
        } else {
            completion(.authorized)
        }
    }

    func requestAuthorization() async throws -> Bool {
        lock.withLock { questions += 1 }
        var answers = answer.stream.makeAsyncIterator()
        return await answers.next() ?? false
    }

    func allow() {
        answer.continuation.yield(true)
        answer.continuation.finish()
    }

    func add(_ request: UNNotificationRequest, completion: @escaping @Sendable (any Error?) -> Void) {
        lock.withLock {
            requests.append(request)
            if delaysDelivery {
                completions.append(completion)
            }
        }
        if !delaysDelivery {
            completion(nil)
        }
    }

    func getIdentifiers(_ completion: @escaping @Sendable ([String]) -> Void) {
        completion([])
    }

    func remove(identifiers: [String]) {
        lock.withLock { removed.append(contentsOf: identifiers) }
    }

    func finishAuthorization(_ status: UNAuthorizationStatus = .authorized) {
        let callback = lock.withLock {
            defer { authorization = nil }
            return authorization
        }
        callback?(status)
    }

    func finishDelivery() {
        let callbacks = lock.withLock {
            defer { completions.removeAll() }
            return completions
        }
        callbacks.forEach { $0(nil) }
    }
}

private func awaitNotification(_ condition: () -> Bool) async {
    for _ in 0 ..< 200 where !condition() {
        await Task.yield()
    }
    #expect(condition())
}

@Test func `a background notification never starts a permission request`() async throws {
    let driver = NotificationDriver(delaysAuthorization: true)
    let notifications = SessionNotifications(driver: driver)
    let session = try runtimeSession(kind: "local", connection: "local")
    notifications.reconcile(sessions: [session], accountEpoch: 1)
    notifications.post(heading: nil, body: "ready", session: session, cue: .banner)
    driver.finishAuthorization(.notDetermined)
    for _ in 0 ..< 100 {
        await Task.yield()
    }
    #expect(driver.prompts == 0)
    #expect(driver.posted.isEmpty)
    driver.allow()
}

@Test func `a notification may use a permission answer the person already requested`() async throws {
    let driver = NotificationDriver(delaysAuthorization: true)
    let notifications = SessionNotifications(driver: driver)
    let session = try runtimeSession(kind: "local", connection: "local")
    notifications.reconcile(sessions: [session], accountEpoch: 1)
    let request = Task { try await notifications.requestAuthorization() }
    await awaitNotification { driver.prompts == 1 }
    notifications.post(heading: nil, body: "ready", session: session, cue: .banner)
    driver.finishAuthorization(.notDetermined)
    driver.allow()
    let allowed = try await request.value
    #expect(allowed)
    await awaitNotification { driver.posted.count == 1 }
    #expect(driver.prompts == 1)
}

@Test func `session notification pending authorization cannot cross restart or account`() async throws {
    let driver = NotificationDriver(delaysAuthorization: true)
    let notifications = SessionNotifications(driver: driver)
    let session = try runtimeSession(kind: "local", connection: "local")
    notifications.reconcile(sessions: [session], accountEpoch: 1)
    notifications.post(heading: nil, body: "old", session: session, cue: .banner)
    notifications.clear()
    notifications.reconcile(sessions: [session], accountEpoch: 1)
    driver.finishAuthorization()
    for _ in 0 ..< 100 {
        await Task.yield()
    }
    #expect(driver.posted.isEmpty)
    notifications.post(heading: nil, body: "another account", session: session, cue: .banner)
    notifications.reconcile(sessions: [session], accountEpoch: 2)
    driver.finishAuthorization()
    for _ in 0 ..< 100 {
        await Task.yield()
    }
    #expect(driver.posted.isEmpty)
}

@Test func `session notification coalesces and bounds inflight work`() async throws {
    let driver = NotificationDriver(delaysDelivery: true)
    let notifications = SessionNotifications(driver: driver)
    let sessions = try (0 ..< 40).map { _ in try runtimeSession(UUIDv7.generate(), kind: "local", connection: "local") }
    notifications.reconcile(sessions: sessions, accountEpoch: 1)
    for session in sessions {
        notifications.post(heading: String(repeating: "x", count: 2000), body: "ready", session: session, cue: .banner)
        notifications.post(heading: nil, body: "duplicate", session: session, cue: .banner)
    }
    await awaitNotification { driver.posted.count == 32 }
    #expect(Set(driver.posted.map(\.identifier)).count == 32)
    #expect(driver.posted.allSatisfy { $0.content.subtitle.count == 1024 })
    notifications.clear()
    driver.finishDelivery()
}

@Test func `session notification withdraws on replacement and on another account`() async throws {
    let driver = NotificationDriver()
    let notifications = SessionNotifications(driver: driver)
    let session = try runtimeSession(kind: "local", connection: "local")
    notifications.reconcile(sessions: [session], accountEpoch: 1)
    notifications.post(heading: nil, body: "ready", session: session, cue: .banner)
    await awaitNotification { driver.posted.count == 1 }
    let old = try #require(driver.posted.first?.identifier)
    let replacement = try JSONDecoder().decode(RuntimeSession.self, from: JSONEncoder().encode([
        "id": JSONValue.string(session.id), "incarnationId": .string(UUIDv7.generate()),
        "kind": .string("local"), "name": .string("Replacement"), "isOwner": .bool(true),
        "status": .string("running"), "attention": .bool(false), "hidden": .bool(false), "working": .bool(false),
        "connectionState": .string("local"), "sharedWith": .array([]), "shownFace": .string("terminal"),
    ]))
    notifications.reconcile(sessions: [replacement], accountEpoch: 1)
    #expect(driver.withdrawn.contains(old))
    notifications.post(heading: nil, body: "new", session: replacement, cue: .banner)
    await awaitNotification { driver.posted.count == 2 }
    let current = try #require(driver.posted.last?.identifier)
    notifications.reconcile(sessions: [replacement], accountEpoch: 2)
    #expect(driver.withdrawn.contains(current))
}
