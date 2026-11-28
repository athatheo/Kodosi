import Foundation

/// The faces that a person picked for terminals, in the form that the app keeps between its starts.
public struct FacePicks: Equatable, Sendable {
    private struct Entry: Codable, Equatable, Sendable {
        let id: String
        let pick: FacePick
        let owner: String?
        let host: String?
    }

    private static let limit = 64

    private var entries: [Entry] = []

    public init(saved: Data? = nil) {
        entries = saved.flatMap { try? JSONDecoder().decode([Entry].self, from: $0) } ?? []
    }

    public var saved: Data? {
        try? JSONEncoder().encode(entries)
    }

    public var values: [String: FacePick] {
        Dictionary(entries.map { ($0.id, $0.pick) }, uniquingKeysWith: { _, newest in newest })
    }

    public mutating func pick(_ face: TerminalFace, for id: String, over own: TerminalFace?, session: RuntimeSession?) {
        entries.removeAll { $0.id == id }
        entries.append(Entry(id: id, pick: FacePick(face, over: own), owner: session?.ownerUserId, host: session?.hostDeviceId))
        entries.removeFirst(max(0, entries.count - Self.limit))
    }

    /// Moves the pick of a terminal that restarted to the terminal that continues it, and drops a pick that
    /// its terminal's agent replaced. The pick of a terminal that the list does not have stays, because its
    /// computer can be away.
    public mutating func follow(_ sessions: [RuntimeSession]) {
        entries = entries.compactMap { entry in
            guard let session = sessions.first(where: { $0.id == entry.id })
                ?? sessions.restart(of: entry.id, owner: entry.owner, host: entry.host)
            else { return entry }
            guard session.keeps(entry.pick) else { return nil }
            return Entry(id: session.id, pick: entry.pick, owner: session.ownerUserId, host: session.hostDeviceId)
        }
    }
}
