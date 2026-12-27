import Foundation
import Observation

@MainActor
@Observable
public final class PeopleStore {
    private struct Snapshot: Decodable {
        let friends: [FriendEntry]
        let incoming: [PersonEntry]
        let outgoing: [PersonEntry]
        let blocked: [PersonEntry]
    }

    public private(set) var friends: [FriendEntry] = []
    public private(set) var incoming: [PersonEntry] = []
    public private(set) var outgoing: [PersonEntry] = []
    public private(set) var blocked: [PersonEntry] = []
    public private(set) var ownInvite: String?
    public private(set) var ownInviteCode: [String]?
    public private(set) var userId: String?
    public private(set) var loaded = false
    public private(set) var inFlight: Set<String> = []
    public private(set) var sendingRequest = false
    public private(set) var fetchingInvite = false

    @ObservationIgnored private let commands: CommandSink

    public init(commands: CommandSink) {
        self.commands = commands
    }

    public var isEmpty: Bool {
        friends.isEmpty && incoming.isEmpty && outgoing.isEmpty
    }

    public var eligibleFriendIds: Set<String> {
        Set(friends.lazy.filter { !$0.identityChanged }.map(\.userId))
    }

    public func share(_ expected: SessionAudience, with users: Set<String>, current: RuntimeSession?) async throws {
        try await commands.share("session.share", expected: expected, current: current, fields: [
            "userIds": .strings(users.sorted()),
        ])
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
        inFlight = []
        fetchingInvite = false
    }

    public func receive(_ event: RuntimeEvent) throws {
        guard event.type == "friends.snapshot" else { throw UntakenEvent() }
        let next = try event.decoded(as: Snapshot.self)
        (friends, incoming, outgoing, blocked) = (next.friends, next.incoming, next.outgoing, next.blocked)
        loaded = true
    }

    public func name(of id: String, account: AccountStore, projects: ProjectStore) -> String? {
        if id == account.userId {
            return account.selfName
        }
        return friend(id)?.personName ?? projects.member(id)?.personName
    }

    public func friend(_ id: String) -> FriendEntry? {
        friends.first { $0.userId == id }
    }

    public func isBusy(_ handle: String) -> Bool {
        inFlight.contains(handle.lowercased())
    }

    public func refresh() async {
        _ = try? await commands.request("friends.refresh")
    }

    /// Fetches the invite unless it is there or on its way.
    public func loadInvite() {
        guard ownInvite == nil, !fetchingInvite else { return }
        commands.attempt { [self] in try await invite() }
    }

    /// The text that lets somebody else become a friend.
    @discardableResult
    public func invite() async throws -> String {
        fetchingInvite = true
        defer { fetchingInvite = false }
        let owner = userId
        let answer = try await commands.request("friends.invite")
        let text: String = try answer.value("text")
        guard owner == userId else { throw RuntimeError.accountChanged }
        ownInvite = text
        ownInviteCode = try? answer.value("qr")
        return text
    }

    public func befriend(_ text: String) async throws {
        let username = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !username.isEmpty else { return }
        sendingRequest = true
        defer { sendingRequest = false }
        _ = try await commands.request("friends.befriend", ["username": .string(username)])
    }

    public func accept(_ request: PersonEntry) {
        act("friends.request.accept", on: request.handle)
    }

    public func decline(_ request: PersonEntry) {
        act("friends.request.reject", on: request.handle)
    }

    public func cancel(_ request: PersonEntry) {
        act("friends.request.cancel", on: request.handle)
    }

    public func remove(_ friend: FriendEntry) {
        act("friends.remove", on: friend.handle)
    }

    public func block(handle: String) {
        act("friends.block", on: handle)
    }

    public func unblock(_ person: PersonEntry) {
        act("friends.unblock", on: person.handle)
    }

    public func trust(_ friend: FriendEntry) {
        act("friends.identity.trust", on: friend.handle)
    }

    public func verify(_ friend: FriendEntry, invite: String) {
        let invite = invite.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !invite.isEmpty else { return }
        act("friends.verify", on: friend.handle, ["invite": .string(invite)])
    }

    private func act(_ type: String, on handle: String, _ fields: JSONValue = [:]) {
        let person = handle.lowercased()
        guard inFlight.insert(person).inserted else { return }
        var fields = fields
        fields["username"] = .string(handle)
        commands.perform(type, fields) { [weak self] in
            self?.inFlight.remove(person)
        }
    }
}
