import Foundation
import KodosiBridge
@testable import KodosiMobileCore
import Testing

struct ShareInboxTests {
    private let inbox = ShareInbox(root: URL.cachesDirectory.appending(path: UUID().uuidString))

    @Test func `a locked app restoring the same account keeps pending shares until unlock`() async throws {
        defer { try? FileManager.default.removeItem(at: inbox.root) }
        let owner = try #require(try inbox.bind(to: "first"))
        var saved = try inbox.begin(for: owner, destination: .dosi(device: nil))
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
        model.resolveShares()
        #expect(try inbox.items(for: owner) == [saved])
        try give("auth.ready", "first", 3, ready)
        #expect(lock.locked && model.sendingShare == nil && model.shareRoute == nil)
        lock.unlock()
        for _ in 0 ..< 20 where lock.locked {
            await Task.yield()
        }
        model.resolveShares()
        #expect(!lock.locked && model.shareRoute == .dosi)
    }

    @Test func `an open extension cannot publish into another sign-in and old targets never leak`() throws {
        defer { try? FileManager.default.removeItem(at: inbox.root) }
        let first = try #require(try inbox.bind(to: "first"))
        let targets = ShareTargets(
            defaultComputer: "mac-1",
            computers: [.init(device: "mac-1", name: "MacBook")],
            sessions: [.init(id: "s-1", name: "kodosi-web", subtitle: "Claude Code · MacBook", agent: "claude", chat: true, waiting: false, owner: true)],
            locked: false,
        )
        try inbox.updateTargets(targets, for: first)
        var saved = try inbox.begin(for: first, destination: .session(id: "s-1"))
        saved.text = "Private caption"
        try inbox.publish(saved, for: first)
        var unfinished = try inbox.begin(for: first, destination: .dosi(device: "mac-1"))
        unfinished.text = "Still open in the share sheet"

        let reopened = ShareInbox(root: inbox.root)
        #expect(try reopened.bind(to: "first") == first)
        #expect(try reopened.targets(for: first) == targets)
        #expect(try reopened.items(for: first) == [saved])
        _ = try reopened.bind(to: nil)
        #expect(try reopened.owner() == nil)
        let second = try #require(try reopened.bind(to: "second"))
        #expect(throws: ShareInbox.Failure.signedOut) { try inbox.publish(unfinished, for: first) }
        #expect(try reopened.items(for: second).isEmpty)
        #expect(try reopened.targets(for: second).sessions.isEmpty)
        let returned = try #require(try reopened.bind(to: "first"))
        #expect(returned.generation != first.generation)
        #expect(try reopened.items(for: returned).isEmpty)
    }

    @Test func `a full inbox refuses a share without evicting an unhandled one and expires abandoned imports`() throws {
        defer { try? FileManager.default.removeItem(at: inbox.root) }
        let owner = try #require(try inbox.bind(to: "first"))
        let now = Date()
        var saved = try inbox.begin(for: owner, destination: .dosi(device: nil), now: now)
        saved.text = "Keep this"
        try inbox.publish(saved, for: owner)
        for _ in 0 ..< 3 {
            _ = try inbox.begin(for: owner, destination: .dosi(device: nil), now: now)
        }
        #expect(throws: ShareInbox.Failure.full) { try inbox.begin(for: owner, destination: .dosi(device: nil), now: now) }
        #expect(try inbox.items(for: owner, now: now.addingTimeInterval(3601)) == [saved])
        _ = try inbox.begin(for: owner, destination: .dosi(device: nil), now: now.addingTimeInterval(3601))
        #expect(try inbox.items(for: owner, now: now.addingTimeInterval(8 * 86400)).isEmpty)
    }

    @Test func `file imports cannot escape the protected share or exceed its remaining byte budget`() throws {
        defer { try? FileManager.default.removeItem(at: inbox.root) }
        let owner = try #require(try inbox.bind(to: "first"))
        var item = try inbox.begin(for: owner, destination: .session(id: "s-1"))
        let source = inbox.root.appending(path: "source")
        try Data([1, 2, 3]).write(to: source)
        #expect(throws: ShareInbox.Failure.unreadable) { try inbox.copy(source, name: "../owner", index: 0, into: item, remaining: 3) }
        #expect(throws: ShareInbox.Failure.unreadable) { try inbox.copy(source, name: "private", index: 0, into: item, remaining: 3, external: true) }
        #expect(throws: ShareInbox.Failure.tooLarge) { try inbox.copy(source, name: "same.pdf", index: 0, into: item, remaining: 2) }
        for index in 0 ..< 2 {
            #expect(try inbox.copy(source, name: "same.pdf", index: index, into: item, remaining: 3) == 3)
            item.names.append("same.pdf")
        }
        let files = inbox.files(of: item)
        #expect(Set(files).count == 2)
        #expect(try Data(contentsOf: files[1]) == Data([1, 2, 3]))
        let attributes = try FileManager.default.attributesOfItem(atPath: files[0].path)
        #expect(attributes[.posixPermissions] as? Int == 0o600)
        #if !targetEnvironment(simulator)
            #expect(attributes[.protectionKey] as? String == FileProtectionType.complete.rawValue)
        #endif
        try inbox.remove(item)
        #expect(!FileManager.default.fileExists(atPath: files[0].path))
        #expect(FileManager.default.fileExists(atPath: source.path))
    }

    @Test func `share deep link parses only valid share URLs`() throws {
        let id = UUID()
        let url = ShareInbox.url(for: id)
        #expect(ShareInbox.itemId(from: url) == id)
        #expect(try ShareInbox.itemId(from: #require(URL(string: "kodosi://share/not-a-uuid"))) == nil)
        #expect(try ShareInbox.itemId(from: #require(URL(string: "kodosi://invite/\(id.uuidString)"))) == nil)
        #expect(try ShareInbox.itemId(from: #require(URL(string: "https://kodosi.com/share/\(id.uuidString)"))) == nil)
    }
}
