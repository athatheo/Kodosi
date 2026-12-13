import Foundation
import KodosiBridge
import Testing

private func entry(_ id: String, directory: String? = nil, host: String? = nil, shared: Bool = false, offline: Bool = false) throws -> RuntimeSession {
    var fields: [String: JSONValue] = [
        "id": .string(id), "incarnationId": .string("\(id)-run"), "name": .string(id),
        "kind": .string(host == nil ? "local" : "remote"), "program": .string("codex"),
        "isOwner": .bool(!shared), "working": .bool(false), "status": .string(offline ? "offline" : "running"),
        "attention": .bool(false), "hidden": .bool(false), "sharedWith": .array([]), "shownFace": .string("terminal"),
        "connectionState": .string(host == nil ? "local" : offline ? "offline" : "connected"),
    ]
    fields["hostDeviceId"] = host.map(JSONValue.string)
    fields["hostName"] = host.map(JSONValue.string)
    fields["workingDir"] = directory.map(JSONValue.string)
    if shared {
        fields["ownerName"] = .string("Maria")
        fields["ownerUserId"] = .string("user-2")
    }
    return try JSONDecoder().decode(RuntimeSession.self, from: JSONEncoder().encode(fields))
}

@Test func `pin order and folder actions survive stale preferences`() throws {
    let sessions = try [
        entry("01", directory: "/a"), entry("02", directory: "/b"), entry("03"),
        entry("04", directory: "/b"), entry("05", directory: "/c"),
    ]
    let list = SessionListing(
        sessions, pins: ["05", "missing", "04", "05"],
        folderOrder: ["local:", "local:/b", "local:/a", "local:/b"],
    )
    #expect(list.pinned.map(\.id) == ["05", "04"])
    #expect(list.sessions.map(\.id) == ["05", "04", "02", "01", "03"])
    let folders = try #require(list.computers.first?.folders)
    #expect(folders.map(\.directory) == ["/b", "/a", nil])
    #expect(folders.first?.newestAgentTerminal?.id == "04")
    #expect(SessionListing(sessions, pins: sessions.map(\.id)).computers.isEmpty)
}

@Test func `shared computer names and offline status remain distinct`() throws {
    let sessions = try [
        entry("1", directory: "/work", host: "Mini", shared: true),
        entry("2", directory: "/work", host: "Air", shared: true, offline: true),
        entry("3", host: "Server"), entry("4"),
    ]
    let list = SessionListing(sessions)
    #expect(list.computers.map(\.id) == ["local", "Server", "Air", "Mini"])
    #expect(list.computers.suffix(2).map(\.title) == ["Maria · Air", "Maria · Mini"])
    #expect(list.computers.map(\.away) == [false, false, true, false])
    #expect(list.computers.last?.folders.first?.canStartTerminal == false)
    let one = SessionListing([sessions[0]]) { _ in "Mini · abc" }
    #expect(one.computers.first?.title == "Maria · Mini · abc")
}
