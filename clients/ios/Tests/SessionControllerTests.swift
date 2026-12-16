import Foundation
import KodosiBridge
import KodosiKit
@testable import KodosiMobileCore
import Testing

struct SessionControllerTests {
    private let model = AppModel()

    init() throws {
        model.commands.transport { data in
            RuntimeContract.verify(data)
            return Int32(KODOSI_FFI_OK)
        }
        try deliver("auth.ready", ["userId": "user-1", "enrolled": true])
        try deliver("sessions.snapshot", ["sessions": [sessionEntry("s1")]])
    }

    @Test(arguments: [false, true])
    func `a session moves only to a restart of itself on the same computer of the same person`(ending: Bool) throws {
        let controller = SessionController(sessionId: "s1", store: model.sessions, lock: model.lock)
        controller.appear(active: true)
        try deliver("sessions.snapshot", ["sessions": [
            sessionEntry("elsewhere", host: "Air", restoredFrom: "s1"),
            sessionEntry("someone", owner: false, restoredFrom: "s1"),
            sessionEntry("other", restoredFrom: "s9"),
        ]])
        controller.refresh()
        #expect(controller.sessionId == "s1")
        if ending { controller.noteEnding() }
        try deliver("sessions.snapshot", ["sessions": [sessionEntry("s2", restoredFrom: "s1")]])
        controller.refresh()
        #expect(controller.sessionId == (ending ? "s1" : "s2"))
        controller.disappear()
    }

    @Test func `search excludes hidden sessions and finds a shared session by host or agent`() throws {
        var hidden = sessionEntry("Studio")
        hidden["hidden"] = true
        try deliver("sessions.snapshot", ["sessions": [hidden, sessionEntry("one", owner: false)]])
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

private func sessionEntry(
    _ id: String,
    owner: Bool = true,
    host: String = "Studio",
    restoredFrom: String? = nil,
) -> [String: Any] {
    var entry: [String: Any] = [
        "id": id, "incarnationId": "\(id)-1", "kind": "remote", "program": "claude",
        "programStatus": ["state": "working"], "working": true, "name": id, "isOwner": owner, "status": "running",
        "attention": false, "hidden": false, "connectionState": "connected", "sharedWith": [], "shownFace": "terminal", "hostName": host, "hostDeviceId": "device-\(host)",
        "ownerUserId": owner ? "user-1" : "user-2", "ownerName": owner ? "Me" : "Maria",
    ]
    if let restoredFrom {
        entry["restoredFrom"] = restoredFrom
    }
    return entry
}
