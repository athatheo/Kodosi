import Foundation

public func refers(_ reference: String, to id: String, named name: String) -> Bool {
    guard !reference.isEmpty else { return false }
    return id == reference || (reference.count >= 4 && id.hasSuffix(reference))
        || name.caseInsensitiveCompare(reference) == .orderedSame
}

public extension [RuntimeSession] {
    func restart(of id: String, owner: String?, host: String?) -> RuntimeSession? {
        first { $0.restoredFrom == id && $0.ownerUserId == owner && $0.hostDeviceId == host }
    }

    func notificationTarget(_ id: String) -> RuntimeSession? {
        let listed = filter { !$0.hidden }
        return listed.first { $0.id == id } ?? listed.first { $0.restoredFrom == id && $0.isOwner }
    }
}

public func referred<Item>(_ reference: String, in items: [Item], id: KeyPath<Item, String>, name: KeyPath<Item, String>) -> Item? {
    guard !reference.isEmpty else { return nil }
    return items.first { $0[keyPath: id] == reference || $0[keyPath: name] == reference }
        ?? items.first { refers(reference, to: $0[keyPath: id], named: $0[keyPath: name]) }
}

public struct ProgramStatus: Decodable, Equatable, Sendable {
    public enum Kind: String, Decodable, Sendable { case permission, question, auth }

    public let kind: Kind?
    public let progress: Int?
    public let title: String?
    public let message: String?

    public var caption: String? {
        let text = [title, message].compactMap(\.self).joined(separator: ": ")
        return text.isEmpty ? nil : text
    }
}

public struct TerminalContext: Decodable, Equatable, Sendable {
    public let place: TerminalPlace?
    public let root: Bool
}

public struct BranchChanges: Decodable, Equatable, Sendable {
    public let added: Int
    public let removed: Int
}

public struct TerminalPlace: Decodable, Equatable, Sendable {
    public enum Kind: String, Decodable, Sendable { case remote, container, vm }

    public let kind: Kind
    public let name: String
}

public enum TerminalLook: String, Decodable, Sendable {
    case dark, light
}

public enum SessionFace: String, Decodable, Hashable, Sendable {
    case terminal, chat
}

public struct RuntimeSession: Decodable, Equatable, Identifiable, Sendable {
    public enum Kind: String, Decodable, Sendable { case local, remote }
    public enum Status: String, Decodable, Sendable { case running, reconnecting, offline, closing }
    public enum Connection: String, Decodable, Sendable { case local, connecting, connected, offline, blocked }
    public enum Waiting: String, Decodable, Sendable { case blocked, done, error }

    public let id: String
    public let incarnationId: String
    public let kind: Kind
    public let program: String?
    public let programAccount: Int?
    public let programOutside: Bool?
    public let programNote: String?
    public let programSettings: AgentSettings?
    public let programLive: AgentLive?
    public let programPending: AgentSettings?
    public let repository: Bool?
    public let programStatus: ProgramStatus?
    public let working: Bool
    public let waiting: Waiting?
    public let activity: String?
    public let context: TerminalContext?
    public let canvas: Canvas?
    public let face: SessionFace?
    public let shownFace: SessionFace
    public let startingChat: Bool?
    private let helpers: Int?
    private let look: TerminalLook?
    public let name: String
    public let workingDir: String?
    public let repositoryDir: String?
    public let ownerUserId: String?
    public let ownerName: String?
    public let hostDeviceId: String?
    public let hostName: String?
    public let isOwner: Bool
    public let status: Status
    public let connectionState: Connection
    public let stalled: Bool?
    public let direct: Bool?
    public let showsScreen: Bool?
    public let message: String?
    public let projectId: String?
    public let projectName: String?
    public let connectedUsers: [String]?
    public let sharedWith: [String]
    public let restoredFrom: String?
    private let stopped: Bool?
    public let changes: BranchChanges?
    public let attention: Bool
    private let unread: Bool?
    public let hidden: Bool
    private let dosi: Bool?

    public var isDosi: Bool {
        dosi == true
    }

    public var groupDir: String? {
        repositoryDir.flatMap { $0.isEmpty ? nil : $0 } ?? workingDir
    }

    public var repositoryName: String? {
        repositoryDir.flatMap { $0.isEmpty ? nil : HostPath.folderName($0) }
    }

    public var terminalLook: TerminalLook {
        look ?? .dark
    }

    public var workingHelpers: Int {
        helpers ?? 0
    }

    public var needsUser: Bool {
        waiting == .blocked
    }

    public var unseen: Bool {
        attention || unread == true
    }

    public var progress: Int? {
        working ? programStatus?.progress : nil
    }

    public var place: TerminalPlace? {
        context?.place
    }

    public var runsAsRoot: Bool {
        context?.root == true
    }

    public var isTroubled: Bool {
        connectionState == .blocked || status == .offline || (connectionState == .offline && message != nil)
    }

    public var folderName: String? {
        workingDir.map(HostPath.folderName)
    }

    public var isConnected: Bool {
        connectionState == .local || connectionState == .connected
    }

    public var showsChatProgress: Bool {
        shownFace == .chat && (startingChat == true || status == .closing)
    }

    public var canControl: Bool {
        isConnected && status == .running
    }

    public var offersContinue: Bool {
        stopped == true && canControl && !working
    }

    public var waitsForConnection: Bool {
        kind == .remote && isConnected && (status == .reconnecting || stalled == true)
    }

    public var hostOffline: Bool {
        kind == .remote && status == .offline
    }

    public func unreachable(online: Bool) -> Bool {
        kind == .remote && !online && connectionState != .blocked
    }

    public var canClose: Bool {
        canControl || hostOffline
    }

    public var canOpen: Bool {
        status != .closing && connectionState != .blocked
    }

    public var canCall: Bool {
        isOwner || isConnected
    }

    public var localDirectory: String? {
        kind == .local ? workingDir : nil
    }

    public var hostLabel: String {
        kind == .local ? String(localized: "This Mac", bundle: .module)
            : hostName ?? ownerName ?? String(localized: "Remote computer", bundle: .module)
    }

    public var otherComputer: String? {
        kind == .local ? nil : hostLabel
    }

    public var pathLabel: String? {
        direct == true ? String(localized: "Straight connection", bundle: .module) : nil
    }

    public var statusLabel: String {
        switch (connectionState, status) {
        case (.blocked, _): String(localized: "No access", bundle: .module)
        case (_, .offline): String(localized: "\(hostLabel) is offline", bundle: .module)
        case (.offline, _): String(localized: "Not connected", bundle: .module)
        case (.connecting, _): String(localized: "Connecting", bundle: .module)
        case (_, .running): String(localized: "Running", bundle: .module)
        case (_, .reconnecting): String(localized: "Reconnecting", bundle: .module)
        case (_, .closing): String(localized: "Closing", bundle: .module)
        }
    }

    public func statusLabel(online: Bool) -> String {
        unreachable(online: online) ? String(localized: "Offline", bundle: .module) : statusLabel
    }

    public func hostState(online: Bool) -> String? {
        if status == .offline || unreachable(online: online) {
            return statusLabel(online: online)
        }
        return isConnected ? pathLabel : message ?? statusLabel
    }
}
