import Foundation
import Observation

@MainActor
@Observable
public final class PeopleStore {
    public private(set) var friends: [FriendEntry] = []
    public private(set) var incoming: [FriendRequestEntry] = []
    public private(set) var outgoing: [FriendRequestEntry] = []
    public private(set) var blocked: [BlockedEntry] = []
    public private(set) var ownInvite: String?
    public private(set) var ownInviteCode: [String]?
    public private(set) var userId: String?
    public private(set) var loaded = false
    public private(set) var revision = 0
    public private(set) var inFlight: Set<String> = []
    public private(set) var sendingRequest = false
    public private(set) var fetchingInvite = false

    @ObservationIgnored private let commands: CommandSink
    @ObservationIgnored private var settleTask: Task<Void, Never>?
    @ObservationIgnored private var settleBy: ContinuousClock.Instant?

    public init(commands: CommandSink) {
        self.commands = commands
    }

    public var isEmpty: Bool {
        friends.isEmpty && incoming.isEmpty && outgoing.isEmpty
    }

    public func reset(userId: String?) {
        self.userId = userId
        friends = []
        incoming = []
        outgoing = []
        blocked = []
        ownInvite = nil
        ownInviteCode = nil
        loaded = false
        settle()
    }

    public func receive(_ event: RuntimeEvent) throws {
        switch event.type {
        case "friends.snapshot":
            friends = try event.value("friends")
            incoming = try event.value("incoming")
            outgoing = try event.value("outgoing")
            blocked = try event.value("blocked")
            loaded = true
            revision += 1
            settle()
        case "friends.result" where event.string("operation") == "friends.invite":
            ownInvite = event.string("text")
            ownInviteCode = try? event.value("qr", as: [String].self)
            fetchingInvite = false
        default:
            break
        }
    }

    public func absorb(error event: RuntimeEvent) {
        guard event.type == "friends.error" else { return }
        settle()
    }

    public func name(of id: String) -> String? {
        friend(id)?.personName
    }

    public func friend(_ id: String) -> FriendEntry? {
        friends.first { $0.userId == id }
    }

    public func isBusy(_ handle: String) -> Bool {
        inFlight.contains(handle.lowercased())
    }

    public func refresh() async {
        let before = revision
        commands.perform("friends.refresh")
        await RefreshWait.until { revision != before }
    }

    public func requestInvite() {
        guard !fetchingInvite else { return }
        fetchingInvite = true
        commands.perform("friends.invite")
        armSettle()
    }

    public nonisolated static func handle(in text: String) -> String? {
        let text = text.trimmingCharacters(in: .whitespacesAndNewlines)
        let parts = text.split(separator: ":", omittingEmptySubsequences: false)
        let handle = parts.count == 3 && parts[0] == "kodosi" ? String(parts[1]) : text.hasPrefix("@") ? String(text.dropFirst()) : text
        let allowed = CharacterSet.alphanumerics.union(CharacterSet(charactersIn: "._-"))
        guard !handle.isEmpty, handle.count <= 64, handle.unicodeScalars.allSatisfy(allowed.contains) else { return nil }
        return handle
    }

    /// Validates a full runtime invite token; links and QR scans only start the add flow for
    /// tokens in this format.
    public nonisolated static func invite(in text: String) -> String? {
        let text = text.trimmingCharacters(in: .whitespacesAndNewlines)
        let parts = text.split(separator: ":", omittingEmptySubsequences: false)
        guard parts.count == 3, parts[0] == "kodosi", handle(in: text) != nil, parts[2].count == 64,
              parts[2].allSatisfy({ $0.isASCII && $0.isHexDigit }) else { return nil }
        return text
    }

    /// Ends when the request went out, after the owner answered the runtime's question.
    public func add(_ text: String) async throws {
        let username = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !username.isEmpty else { return }
        sendingRequest = true
        defer { sendingRequest = false }
        _ = try await commands.request("friends.request.send", ["username": .string(username)])
    }

    /// Makes a person a friend, as the runtime decides: it accepts their request, or sends one.
    public func befriend(_ handle: String) async throws {
        _ = try await commands.request("friends.befriend", ["username": .string(handle)])
    }

    public func accept(_ request: FriendRequestEntry) {
        act("friends.request.accept", on: request.handle)
    }

    public func decline(_ request: FriendRequestEntry) {
        act("friends.request.reject", on: request.handle)
    }

    public func cancel(_ request: FriendRequestEntry) {
        act("friends.request.cancel", on: request.handle)
    }

    public func remove(_ friend: FriendEntry) {
        act("friends.remove", on: friend.handle)
    }

    public func block(handle: String) {
        act("friends.block", on: handle)
    }

    public func unblock(_ person: BlockedEntry) {
        act("friends.unblock", on: person.handle)
    }

    public func report(handle: String, note: String) async throws {
        let note = note.trimmingCharacters(in: .whitespacesAndNewlines)
        _ = try await commands.request("friends.report", ["username": .string(handle), "note": .string(note)])
    }

    public func trust(_ friend: FriendEntry) {
        act("friends.identity.trust", on: friend.handle)
    }

    public func verify(_ friend: FriendEntry, invite: String) {
        let invite = invite.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !invite.isEmpty else { return }
        act("friends.verify", on: friend.handle, ["invite": .string(invite)])
    }

    private func act(_ type: String, on handle: String, _ fields: [String: JSONValue] = [:]) {
        guard !isBusy(handle) else { return }
        var fields = fields
        fields["username"] = .string(handle)
        inFlight.insert(handle.lowercased())
        send(type, fields)
    }

    /// These wait for the owner's answer to the runtime's question before the runtime answers them.
    private static let askingOwner: Set<String> = ["friends.request.accept", "friends.identity.trust", "friends.verify"]

    private func send(_ type: String, _ fields: [String: JSONValue]) {
        commands.perform(type, fields)
        armSettle(after: Self.askingOwner.contains(type) ? SharingApprovals.longestWait : .seconds(20))
    }

    private func armSettle(after wait: Duration = .seconds(20)) {
        let deadline = ContinuousClock.now + wait
        if settleTask != nil, let settleBy, settleBy > deadline {
            return
        }
        settleBy = deadline
        settleTask?.cancel()
        settleTask = Task { [weak self] in
            try? await Task.sleep(until: deadline)
            guard !Task.isCancelled else { return }
            self?.settle()
        }
    }

    private func settle() {
        settleTask?.cancel()
        settleTask = nil
        settleBy = nil
        inFlight = []
        sendingRequest = false
        fetchingInvite = false
    }
}
