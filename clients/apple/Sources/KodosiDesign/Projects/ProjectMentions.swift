import Foundation
import KodosiBridge

public struct ProjectMention: Identifiable, Equatable, Sendable {
    public enum Kind: Equatable, Sendable {
        case person(isSelf: Bool)
        case terminal(AgentKind)
    }

    public let id: String
    public let name: String
    public var detail: String?
    public let kind: Kind
    public let handle: String?

    public init(id: String, name: String, detail: String? = nil, kind: Kind, handle: String? = nil) {
        self.id = id
        self.name = name
        self.detail = detail
        self.kind = kind
        self.handle = handle
    }

    public var isSelf: Bool {
        kind == .person(isSelf: true)
    }

    public var isTerminal: Bool {
        if case .terminal = kind {
            return true
        }
        return false
    }

    public var link: URL? {
        isTerminal && !id.isEmpty ? ProjectMentions.terminalLink(id) : nil
    }
}

public extension ProjectMention {
    init(peer: ChatPeer) {
        self.init(
            id: peer.terminal, name: peer.name, detail: peer.place.isEmpty ? nil : peer.place,
            kind: .terminal(AgentKind(program: peer.agent)),
        )
    }
}

public enum ProjectMentions {
    static let scheme = "kodosi-project"

    public static func terminalLink(_ id: String) -> URL? {
        var components = URLComponents()
        components.scheme = scheme
        components.host = "terminal"
        components.path = "/\(id)"
        return components.url
    }

    public static func terminalId(in url: URL) -> String? {
        guard url.scheme == scheme, url.host() == "terminal" else { return nil }
        let id = url.lastPathComponent
        return id.isEmpty || id == "/" ? nil : id
    }

    public static func targets(members: [ProjectMemberEntry], sessions: [RuntimeSession], userId: String?) -> [ProjectMention] {
        let people = members.map { member in
            ProjectMention(
                id: member.userId, name: member.personName, detail: "@\(member.handle)", kind: .person(isSelf: member.userId == userId),
                handle: member.handle,
            )
        }
        let terminals = sessions.map { session in
            ProjectMention(
                id: session.id, name: session.name, detail: session.agent.isAgent ? session.agent.label : session.hostLabel,
                kind: .terminal(session.agent),
            )
        }
        return people + terminals
    }

    struct Named {
        let names: [String]
        private let targets: [ProjectMention]

        init(_ targets: [ProjectMention]) {
            var names: [String] = []
            var named: [ProjectMention] = []
            for target in targets {
                for name in [target.name, target.handle ?? ""] where !name.isEmpty {
                    names.append(name)
                    named.append(target)
                }
            }
            self.names = names
            self.targets = named
        }

        func target(of run: ProseRun) -> ProjectMention? {
            run.mention.flatMap { targets.indices.contains($0) ? targets[$0] : nil }
        }
    }

    @MainActor
    public static func mentionsSelf(_ text: String, targets: [ProjectMention]) -> Bool {
        let named = Named(targets)
        return PersonWords.runs(of: text, names: named.names).contains { named.target(of: $0)?.isSelf == true }
    }

    public static func query(in draft: String) -> String? {
        guard let at = draft.lastIndex(of: "@") else { return nil }
        if at != draft.startIndex, isWord(draft[draft.index(before: at)]) {
            return nil
        }
        let tail = draft[draft.index(after: at)...]
        guard tail.count <= 40, !tail.contains(where: \.isNewline),
              tail.split(separator: " ", omittingEmptySubsequences: false).count <= 3
        else { return nil }
        return String(tail)
    }

    public static func complete(_ draft: String, with target: ProjectMention) -> String {
        completion(in: draft, at: draft.endIndex, with: target).text
    }

    static func completion(in draft: String, at caret: String.Index, with target: ProjectMention) -> (text: String, offset: Int) {
        guard let at = draft[..<caret].lastIndex(of: "@") else {
            return (draft, draft.distance(from: draft.startIndex, to: caret))
        }
        let suffix = draft[caret...]
        var prefix = String(draft[..<at]) + "@\(target.name)"
        if suffix.first.map(isWord) ?? true {
            prefix += " "
        }
        return (prefix + suffix, prefix.count)
    }

    public static func start(_ draft: String) -> String {
        guard query(in: draft) == nil else { return draft }
        return draft + (draft.isEmpty || draft.hasSuffix(" ") || draft.hasSuffix("\n") ? "@" : " @")
    }

    public static func suggestions(for query: String, in targets: [ProjectMention]) -> [ProjectMention] {
        let needle = query.lowercased()
        let candidates = targets.filter { !$0.isSelf }
        guard !needle.isEmpty else { return Array(candidates.prefix(6)) }
        let starts = candidates.filter { $0.name.lowercased().hasPrefix(needle) }
        let contains = candidates.filter { !$0.name.lowercased().hasPrefix(needle) && $0.name.lowercased().contains(needle) }
        return Array((starts + contains).prefix(6))
    }

    private static func isWord(_ character: Character) -> Bool {
        character.isLetter || character.isNumber || character == "_"
    }
}

public extension SessionChat {
    func mention(_ peer: ChatPeer) {
        draft = ProjectMentions.complete(ProjectMentions.start(draft), with: ProjectMention(peer: peer))
        drafted += 1
    }
}
