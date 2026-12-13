import Foundation
import KodosiBridge
import KodosiKit
@testable import KodosiMobileCore
import Testing
import UIKit

struct SessionControllerTests {
    private let model = AppModel()
    private let log = SessionCommandLog()

    init() throws {
        let log = log
        model.commands.transport { data in
            RuntimeContract.verify(data)
            log.append(data)
            return Int32(KODOSI_FFI_OK)
        }
        try deliver("auth.ready", ["userId": "user-1", "enrolled": true])
        try deliver("sessions.snapshot", ["sessions": [sessionEntry("s1", state: "working")]])
        log.clear()
    }

    @Test func `a session moves only to a restart of itself on the same computer of the same person`() throws {
        let controller = SessionController(sessionId: "s1", store: model.sessions, lock: model.lock)
        controller.appear(active: true)
        try deliver("sessions.snapshot", ["sessions": [
            sessionEntry("elsewhere", state: "working", host: "Air", restoredFrom: "s1"),
            sessionEntry("someone", state: "working", owner: false, restoredFrom: "s1"),
            sessionEntry("other", state: "working", restoredFrom: "s9"),
        ]])
        controller.refresh()
        #expect(controller.sessionId == "s1")
        controller.noteEnding()
        try deliver("sessions.snapshot", ["sessions": [sessionEntry("s2", state: "working", restoredFrom: "s1")]])
        controller.refresh()
        #expect(controller.sessionId == "s1")
        controller.disappear()
    }

    @Test func `search excludes hidden sessions and finds a shared session by host or agent`() throws {
        var hidden = sessionEntry("Studio", state: "working")
        hidden["hidden"] = true
        try deliver("sessions.snapshot", ["sessions": [hidden, sessionEntry("one", state: "working", owner: false)]])
        for query in ["", " ONE ", "Maria", "studio", "claude"] {
            #expect(SessionCatalog.matching(model.sessions.entries, query: query).map(\.id) == ["one"])
        }
        #expect(SessionCatalog.matching(model.sessions.entries, query: "missing").isEmpty)
    }

    private func deliver(_ type: String, _ fields: [String: Any] = [:]) throws {
        var payload = fields
        payload["type"] = type
        payload["accountUserId"] = "user-1"
        payload["accountEpoch"] = 1
        let data = try JSONSerialization.data(withJSONObject: payload)
        try model.receive(JSONDecoder().decode(RuntimeEvent.self, from: data))
    }
}

func sessionEntry(
    _ id: String,
    state: String,
    owner: Bool = true,
    host: String = "Studio",
    restoredFrom: String? = nil,
) -> [String: Any] {
    var entry: [String: Any] = [
        "id": id, "incarnationId": "\(id)-1", "kind": "remote", "program": "claude",
        "programStatus": ["state": state], "working": state == "working", "name": id, "isOwner": owner, "status": "running",
        "attention": false, "hidden": false, "connectionState": "connected", "sharedWith": [], "shownFace": "terminal", "hostName": host, "hostDeviceId": "device-\(host)",
        "ownerUserId": owner ? "user-1" : "user-2", "ownerName": owner ? "Me" : "Maria",
    ]
    if ["blocked", "done", "error"].contains(state) {
        entry["waiting"] = state
    }
    if let restoredFrom {
        entry["restoredFrom"] = restoredFrom
    }
    return entry
}

final nonisolated class SessionCommandLog: @unchecked Sendable {
    private let lock = NSLock()
    private var values: [[String: Any]] = []

    func append(_ data: Data) {
        guard let value = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else { return }
        lock.withLock { values.append(value) }
    }

    func clear() {
        lock.withLock { values.removeAll() }
    }
}
