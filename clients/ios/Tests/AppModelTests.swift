import Foundation
import KodosiBridge
import KodosiDesign
import KodosiKit
@testable import KodosiMobileCore
import KodosiTerminalSessions
import SwiftUI
import Testing

struct AppModelTests {
    private let model = AppModel()
    private let sent = SentCommands()

    init() {
        let sent = sent
        model.commands.transport { data in
            RuntimeContract.verify(data)
            sent.append(data)
            return Int32(KODOSI_FFI_OK)
        }
    }

    private func deliver(_ type: String, userId: String? = "user-1", epoch: UInt64 = 1, _ fields: [String: Any] = [:]) throws {
        var payload = fields
        payload["type"] = type
        payload["accountUserId"] = userId ?? NSNull()
        payload["accountEpoch"] = epoch
        let data = try JSONSerialization.data(withJSONObject: payload)
        try model.receive(JSONDecoder().decode(RuntimeEvent.self, from: data))
    }

    @Test func `a folder launch cannot be redirected to another available computer`() async throws {
        let suite = UUID().uuidString
        let defaults = try #require(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }
        defaults.set("b", forKey: NewSession.lastComputerKey)
        let draft = NewSession(request: NewSessionRequest(computer: "a", folder: "/work"), online: ["b"], defaults: defaults)
        draft.prompt = "Only on A"
        draft.chooseDefault(from: ["b", "c"])
        model.commands.transport = { _ in nil }
        let other = model.launcher(for: "b")
        #expect(!draft.ready(in: other))
        let result = await draft.start(in: other, on: model.sessions)
        #expect(result == nil && draft.failure == nil)
        #expect(draft.computer == "a" && draft.prompt == "Only on A")
        #expect(draft.folder(in: model.launcher(for: "a")) == "/work")
    }

    @Test func `a notification tap survives cold account restoration but not a different sign-in`() throws {
        model.push.opened = .init(session: "s1")
        try deliver("system.ready", userId: nil, epoch: 0, ["protocolVersion": RuntimeHandle.expectedProtocolVersion])
        try deliver("auth.ready", ["userId": "user-1", "enrolled": true])
        try deliver("sessions.snapshot", ["sessions": []])
        #expect(model.push.opened?.session == "s1")
        try deliver("auth.ready", userId: "user-2", epoch: 2, ["userId": "user-2", "enrolled": true])
        #expect(model.push.opened == nil)
        model.push.opened = .init(session: "s2")
        try deliver("auth.required", userId: nil, epoch: 3, ["reason": "signedOut"])
        #expect(model.push.opened == nil)
    }

    @Test func `a talk from a cold launch waits for sync and a live trusted computer in the same account`() throws {
        model.wantTalk()
        try deliver("system.ready", userId: nil, epoch: 0, ["protocolVersion": RuntimeHandle.expectedProtocolVersion])
        try deliver("auth.ready", ["userId": "user-1", "enrolled": true])
        #expect(model.talkWanted)
        let mac = ["device": "mac", "name": "Mac"]
        try deliver("devices.list", [
            "selfDeviceId": "iphone", "localDeviceEnrolled": true,
            "devices": [["deviceId": "mac", "label": "Mac", "certIssuedAtMs": 1, "recoveryKey": false]],
        ])
        var snapshot: [String: Any] = [
            "state": "connecting", "shared": true, "last": mac, "workingHere": false,
            "setup": ["picks": []], "agents": [], "instructionsEdited": false,
            "memoryEdited": false, "folder": "", "items": [], "earlier": false, "queued": [], "asks": [],
            "syncProblem": "Project keys are still arriving.",
        ]
        try deliver("dosi.snapshot", ["dosi": snapshot])
        #expect(model.dosi.snapshot?.syncProblem != nil)
        #expect(!model.dosiConnected && model.dosiTalkComputer == nil)
        try deliver("devices.hosts", ["deviceIds": ["mac"]])
        #expect(model.dosiTalkComputer == nil)
        snapshot["state"] = "idle"
        snapshot["syncProblem"] = nil
        try deliver("dosi.snapshot", ["dosi": snapshot])
        #expect(model.dosi.snapshot?.syncProblem == nil)
        #expect(model.dosiTalkComputer?.device == "mac")
        try deliver("connection.state", ["online": false])
        #expect(model.dosiTalkComputer == nil)
        try deliver("devices.hosts", ["deviceIds": []])
        try deliver("connection.state", ["online": true])
        #expect(model.dosiComputer?.device == "mac" && model.dosiTalkComputer == nil)
        try deliver("auth.ready", userId: "user-2", epoch: 2, ["userId": "user-2", "enrolled": true])
        try deliver("dosi.snapshot", ["dosi": snapshot])
        #expect(!model.talkWanted && model.dosi.snapshot == nil && model.dosiTalkComputer == nil)
    }

    @Test func `a late hangup cannot cancel the next talk but losing trust still stops it`() throws {
        try deliver("auth.ready", ["userId": "user-1", "enrolled": true])
        let mac = DosiComputer(device: "mac", name: "Mac")
        try deliver("devices.list", [
            "selfDeviceId": "iphone", "localDeviceEnrolled": true,
            "devices": [["deviceId": "mac", "label": "Mac", "certIssuedAtMs": 1, "recoveryKey": false]],
        ])
        model.dosiTalk.begin(with: mac, names: [])
        try deliver("talk.state", ["talk": NSNull()])
        try deliver("devices.hosts", ["deviceIds": []])
        #expect(model.dosiTalk.phase == .starting && model.dosiComputer?.device == "mac")
        try deliver("devices.list", ["selfDeviceId": "iphone", "localDeviceEnrolled": true, "devices": []])
        #expect(model.dosiTalk.phase == .off && model.dosiTalk.computer == nil)
        #expect(sent.types.contains("talk.stop"))
    }

    @Test func `sign in opens only secure pages and gives the answer back`() throws {
        try deliver("auth.required", userId: nil)
        model.account.signIn()
        #expect(sent.types.last == "auth.login.start")
        try deliver("auth.browser", userId: nil, ["url": "http://example.com"])
        #expect(model.account.stage == .awaitingBrowser(nil))
        #expect(model.account.signInPage == nil)
        let page = "https://auth.kodosi.com/realms/kodosi/protocol/openid-connect/auth?state=s"
        try deliver("auth.browser", userId: nil, ["url": page])
        #expect(model.account.signInPage?.absoluteString == page)
        try model.account.finishSignIn(with: #require(URL(string: "com.kodosi:/auth?state=s&code=c")))
        #expect(sent.types.last == "auth.login.finish")
        #expect(model.account.signInPage == nil)

        try deliver("auth.ready", epoch: 2, ["userId": "user-1", "enrolled": true])
        model.account.deleteAccount()
        try deliver("auth.deletion_pending", epoch: 2, ["confirmationUri": "http://auth.kodosi.com/delete"])
        #expect(model.account.deletion == .confirming(nil))
        #expect(model.account.deletionPage == nil)
    }

    @Test func `the notebook of the phone is known whatever the sign-in does`() throws {
        try deliver("auth.required", userId: nil, epoch: 0)
        try deliver("notes.state", userId: nil, epoch: 0, ["notebook": 1])
        #expect(model.notes.notebook == 1)
        try deliver("auth.finalizing")
        try deliver("notes.state", ["notebook": 2])
        #expect(model.notes.notebook == 2, "the notebook of the account is known before the sign-in is confirmed")
        try deliver("auth.ready", ["userId": "user-1", "enrolled": true])
        try deliver("auth.required", userId: nil, epoch: 2, ["reason": "signedOut"])
        #expect(model.notes.notebook == 2)
        try deliver("notes.state", userId: nil, epoch: 2)
        #expect(model.notes.notebook == nil)
    }

    @Test func `newer account epoch clears earlier state`() throws {
        try deliver("auth.ready", ["userId": "user-1", "enrolled": true])
        try deliver("sessions.snapshot", ["sessions": [session(id: "s1")]])
        try deliver("sharing.approval", [
            "approvalId": UUID().uuidString.lowercased(), "operation": "project.invite", "title": "Invite Ana to Release?",
            "message": "Ana sees its chat and tasks and gets full control of your terminal in it.",
            "consent": "I trust Ana with my computer.", "confirm": "Invite", "asker": NSNull(), "readSeconds": 5,
        ])
        #expect(model.sessions.entries.count == 1)
        #expect(model.approvals.current?.confirm == "Invite")
        try deliver("sessions.snapshot", userId: "user-2", epoch: 2, ["sessions": []])
        #expect(model.sessions.entries.count == 1)
        try deliver("auth.ready", userId: "user-2", epoch: 2, ["userId": "user-2", "enrolled": true])
        #expect(model.sessions.entries.isEmpty)
        #expect(model.approvals.current == nil)
        #expect(model.account.userId == "user-2")
    }

    private func session(id: String) -> [String: Any] {
        [
            "id": id, "incarnationId": "\(id)-1", "kind": "remote", "program": "claude",
            "programStatus": ["state": "working"], "working": true, "name": id, "isOwner": true, "status": "running",
            "attention": false, "hidden": false, "connectionState": "connected", "sharedWith": [], "shownFace": "terminal",
        ]
    }
}

extension CommandSink {
    func transport(_ answer: @escaping @MainActor (Data) -> Int32?) {
        transport = { data in MainActor.assumeIsolated { answer(data) } }
    }
}

final class SentCommands: @unchecked Sendable {
    private let lock = NSLock()
    private var values: [[String: Any]] = []

    func append(_ data: Data) {
        guard let value = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else { return }
        lock.withLock { values.append(value) }
    }

    var types: [String] {
        lock.withLock { values.compactMap { $0["type"] as? String } }
    }
}
