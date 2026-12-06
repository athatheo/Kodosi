import Foundation
import KodosiBridge
@testable import KodosiMobileCore
import Testing

struct DosiShareInboxTests {
    private let inbox = DosiShareInbox(root: URL.cachesDirectory.appending(path: UUID().uuidString))

    @Test func `a locked app restoring the same account keeps its shared draft hidden until unlock`() async throws {
        defer { try? FileManager.default.removeItem(at: inbox.root) }
        let owner = try #require(try inbox.bind(to: "first"))
        var saved = try inbox.begin(for: owner)
        saved.text = "Private caption"
        try inbox.publish(saved, for: owner)
        let suite = UUID().uuidString
        let defaults = try #require(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }
        defaults.set(true, forKey: AppLock.storageKey)
        let lock = AppLock(defaults: defaults, canProve: { true }, ask: { .proved })
        let model = AppModel(shareInbox: inbox, lock: lock)
        func give(_ type: String, _ user: String?, _ epoch: Int, _ fields: [String: Any]) throws {
            var payload = fields
            payload["type"] = type
            payload["accountUserId"] = user ?? NSNull()
            payload["accountEpoch"] = epoch
            try model.receive(JSONDecoder().decode(RuntimeEvent.self, from: JSONSerialization.data(withJSONObject: payload)))
        }
        let ready: [String: Any] = ["userId": "first", "enrolled": true]
        try give("auth.ready", "first", 1, ready)
        try give("system.ready", nil, 2, ["protocolVersion": RuntimeHandle.expectedProtocolVersion])
        try give("auth.restoring", nil, 2, ["reason": "unreadable"])
        model.resolveSharedDrafts()
        #expect(try inbox.drafts(for: owner) == [saved])
        try give("auth.ready", "first", 3, ready)
        #expect(lock.locked && model.sharedDrafts.isEmpty)
        lock.unlock()
        for _ in 0 ..< 20 where lock.locked {
            await Task.yield()
        }
        model.resolveSharedDrafts()
        #expect(!lock.locked && model.sharedDrafts == [saved])
    }

    @Test func `an open extension cannot publish into another sign-in and the old draft never comes back`() throws {
        defer { try? FileManager.default.removeItem(at: inbox.root) }
        let first = try #require(try inbox.bind(to: "first"))
        var saved = try inbox.begin(for: first)
        saved.text = "Private caption"
        try inbox.publish(saved, for: first)
        var unfinished = try inbox.begin(for: first)
        unfinished.text = "Still open in the share sheet"

        let reopened = DosiShareInbox(root: inbox.root)
        #expect(try reopened.bind(to: "first") == first)
        #expect(try reopened.drafts(for: first) == [saved])
        _ = try reopened.bind(to: nil)
        #expect(try reopened.owner() == nil)
        let second = try #require(try reopened.bind(to: "second"))
        #expect(throws: DosiShareInbox.Failure.signedOut) { try inbox.publish(unfinished, for: first) }
        #expect(try reopened.drafts(for: second).isEmpty)
        let returned = try #require(try reopened.bind(to: "first"))
        #expect(returned.generation != first.generation)
        #expect(try reopened.drafts(for: returned).isEmpty)
    }

    @Test func `a full inbox refuses a share without evicting an unhandled one and expires abandoned imports`() throws {
        defer { try? FileManager.default.removeItem(at: inbox.root) }
        let owner = try #require(try inbox.bind(to: "first"))
        let now = Date()
        var saved = try inbox.begin(for: owner, now: now)
        saved.text = "Keep this"
        try inbox.publish(saved, for: owner)
        for _ in 0 ..< 3 {
            _ = try inbox.begin(for: owner, now: now)
        }
        #expect(throws: DosiShareInbox.Failure.full) { try inbox.begin(for: owner, now: now) }
        #expect(try inbox.drafts(for: owner, now: now.addingTimeInterval(3601)) == [saved])
        _ = try inbox.begin(for: owner, now: now.addingTimeInterval(3601))
        #expect(try inbox.drafts(for: owner, now: now.addingTimeInterval(8 * 86400)).isEmpty)
    }

    @Test func `file imports cannot escape the protected draft or exceed its remaining byte budget`() throws {
        defer { try? FileManager.default.removeItem(at: inbox.root) }
        let owner = try #require(try inbox.bind(to: "first"))
        var draft = try inbox.begin(for: owner)
        let source = inbox.root.appending(path: "source")
        try Data([1, 2, 3]).write(to: source)
        #expect(throws: DosiShareInbox.Failure.unreadable) { try inbox.copy(source, name: "../owner", index: 0, into: draft, remaining: 3) }
        #expect(throws: DosiShareInbox.Failure.unreadable) { try inbox.copy(source, name: "private", index: 0, into: draft, remaining: 3, external: true) }
        #expect(throws: DosiShareInbox.Failure.tooLarge) { try inbox.copy(source, name: "same.pdf", index: 0, into: draft, remaining: 2) }
        for index in 0 ..< 2 {
            #expect(try inbox.copy(source, name: "same.pdf", index: index, into: draft, remaining: 3) == 3)
            draft.names.append("same.pdf")
        }
        let files = inbox.files(of: draft)
        #expect(Set(files).count == 2)
        #expect(try Data(contentsOf: files[1]) == Data([1, 2, 3]))
        let attributes = try FileManager.default.attributesOfItem(atPath: files[0].path)
        #expect(attributes[.posixPermissions] as? Int == 0o600)
        #if !targetEnvironment(simulator)
            #expect(attributes[.protectionKey] as? String == FileProtectionType.complete.rawValue)
        #endif
        try inbox.remove(draft)
        #expect(!FileManager.default.fileExists(atPath: files[0].path))
        #expect(FileManager.default.fileExists(atPath: source.path))
    }
}
