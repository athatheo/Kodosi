import Foundation

public struct SessionFolderGroup: Identifiable, Sendable {
    public struct Owner: Equatable, Sendable {
        public let name: String
        public let userId: String?

        public init(name: String, userId: String?) {
            self.name = name
            self.userId = userId
        }
    }

    public let id: String
    public let directory: String?
    public let computer: String?
    public let computerId: String?
    public let owner: Owner?
    public let sessions: [RuntimeSession]
    public let newestAgentTerminal: RuntimeSession?

    public var name: String {
        directory.map(HostPath.folderName) ?? String(localized: "Sessions", bundle: .module)
    }

    public var canStartTerminal: Bool {
        directory != nil && owner == nil && !away
    }

    public var away: Bool {
        computer != nil && !sessions.isEmpty && sessions.allSatisfy(\.hostOffline)
    }
}

public struct SessionComputerGroup: Identifiable, Sendable {
    public let id: String
    public let computer: String?
    public let owner: SessionFolderGroup.Owner?
    public let title: String
    public let folders: [SessionFolderGroup]

    public var away: Bool {
        computer != nil && folders.allSatisfy(\.away)
    }

    public var computerId: String? {
        folders.first?.computerId
    }

    public var sessions: [RuntimeSession] {
        folders.flatMap(\.sessions)
    }

    fileprivate var rank: Int {
        computer == nil ? 0 : owner == nil ? 1 : 2
    }
}

public struct SessionListing: Sendable {
    public let unreads: [RuntimeSession]
    public let pinned: [RuntimeSession]
    public let computers: [SessionComputerGroup]

    public var sessions: [RuntimeSession] {
        var result = unreads + pinned
        for computer in computers {
            for folder in computer.folders {
                result.append(contentsOf: folder.sessions)
            }
        }
        return result
    }

    public init(
        _ sessions: [RuntimeSession],
        unreadSection: Set<String> = [],
        pins: [String] = [],
        folderOrder: [String] = [],
        hostLabel: (RuntimeSession) -> String = \.hostLabel,
    ) {
        let hosts = Dictionary(grouping: sessions.indices) { index in
            let session = sessions[index]
            return session.kind == .local ? "local" : session.hostDeviceId ?? session.ownerUserId ?? session.id
        }
        var shared: [String: Int] = [:]
        for indices in hosts.values {
            let first = sessions[indices[0]]
            if first.kind != .local, !first.isOwner {
                shared[first.ownerUserId ?? first.ownerName ?? "", default: 0] += 1
            }
        }

        let pinOrder = Self.positions(pins)
        var found = [Int?](repeating: nil, count: pins.count)

        func rows(_ members: [Int]) -> ([RuntimeSession], RuntimeSession?) {
            var newest: Int?
            var shown: [RuntimeSession] = []
            shown.reserveCapacity(members.count)
            for index in members {
                let session = sessions[index]
                if session.program != nil, newest.map({ sessions[$0].id < session.id }) ?? true {
                    newest = index
                }
                if unreadSection.contains(session.id) { continue }
                if let pin = pinOrder[session.id] {
                    found[pin] = index
                } else {
                    shown.append(session)
                }
            }
            return (shown, newest.map { sessions[$0] })
        }

        let rank = Self.positions(folderOrder)
        func order(_ folder: SessionFolderGroup) -> (Int, Int, String) {
            (folder.directory == nil ? 1 : 0, rank[folder.id] ?? Int.max, folder.directory ?? "")
        }

        var groups: [SessionComputerGroup] = []
        groups.reserveCapacity(hosts.count)
        for (key, indices) in hosts {
            let first = sessions[indices[0]]
            let remote = first.kind != .local
            let owner = remote && !first.isOwner
                ? SessionFolderGroup.Owner(name: first.ownerName ?? String(localized: "Shared", bundle: .module), userId: first.ownerUserId)
                : nil
            let computer = remote ? hostLabel(first) : nil
            let directories = Dictionary(grouping: indices) { sessions[$0].groupDir ?? "" }
            var folders: [SessionFolderGroup] = []
            folders.reserveCapacity(directories.count)
            for (directory, members) in directories {
                let (shown, newest) = rows(members)
                guard !shown.isEmpty else { continue }
                folders.append(SessionFolderGroup(
                    id: "\(key):\(directory)", directory: directory.isEmpty ? nil : directory, computer: computer,
                    computerId: remote ? first.hostDeviceId : nil, owner: owner, sessions: shown,
                    newestAgentTerminal: newest,
                ))
            }
            guard !folders.isEmpty else { continue }
            folders.sort { order($0) < order($1) }
            let title: String
            if let owner, let computer {
                let multiple = shared[first.ownerUserId ?? first.ownerName ?? "", default: 0] > 1
                title = multiple || computer != first.hostLabel ? "\(owner.name) · \(computer)" : owner.name
            } else {
                title = computer ?? String(localized: "This Mac", bundle: .module)
            }
            groups.append(SessionComputerGroup(id: key, computer: computer, owner: owner, title: title, folders: folders))
        }
        groups.sort { first, second in
            guard first.rank == second.rank else { return first.rank < second.rank }
            let order = first.title.localizedCaseInsensitiveCompare(second.title)
            return order == .orderedSame ? first.id < second.id : order == .orderedAscending
        }
        unreads = unreadSection.isEmpty ? [] : sessions.filter { unreadSection.contains($0.id) }
        pinned = found.compactMap { index in index.map { sessions[$0] } }
        computers = groups
    }

    private static func positions(_ ids: [String]) -> [String: Int] {
        Dictionary(ids.enumerated().lazy.map { ($1, $0) }, uniquingKeysWith: { first, _ in first })
    }
}
