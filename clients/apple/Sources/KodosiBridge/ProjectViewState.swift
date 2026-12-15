import Foundation
import Observation

public enum ProjectPart: Hashable, Sendable {
    case conversation
    case tasks
    case repositories
}

@MainActor
@Observable
public final class ProjectViewState {
    public var message = ""
    public internal(set) var pendingPost: ProjectMessage?
    public var returnedPost: (text: String, reason: String)?
    public internal(set) var sent = 0
    public var failure: String?
    public internal(set) var loading = false
    public internal(set) var readAttempted = false
    public var readFailure: String?
    public private(set) var shown: Set<ProjectPart> = [] {
        didSet {
            fresh.subtract(shown)
            if shown.contains(.conversation), !oldValue.contains(.conversation), followsLatest {
                startedReading()
            }
        }
    }

    public var followsLatest = true {
        didSet {
            if followsLatest, !oldValue, shown.contains(.conversation) {
                startedReading()
            }
        }
    }

    public var readingMessage: String?
    public internal(set) var unread = 0
    public internal(set) var fresh: Set<ProjectPart> = []
    public var notes: [String: String] = [:]
    public var showsDone = false
    public var repositoryFilter: String?

    @ObservationIgnored var startedReading: () -> Void = {}
    @ObservationIgnored private var showing: [ProjectPart: Int] = [:]

    init() {}

    public func show(_ part: ProjectPart) {
        showing[part, default: 0] += 1
        shown.insert(part)
    }

    public func hide(_ part: ProjectPart) {
        let left = (showing[part] ?? 1) - 1
        showing[part] = left > 0 ? left : nil
        if left <= 0 {
            shown.remove(part)
        }
    }

    public var reading: Bool {
        shown.contains(.conversation) && followsLatest
    }

    public var sending: Bool {
        pendingPost != nil
    }

    public var canPost: Bool {
        !sending && returnedPost == nil && message.contains { !$0.isWhitespace }
    }

    public func displayedMessages(_ confirmed: [ProjectMessage]) -> [ProjectMessage] {
        guard let pendingPost else { return confirmed }
        return confirmed + [pendingPost]
    }

    func confirmPost(_ id: String) {
        guard pendingPost?.id == id else { return }
        pendingPost = nil
        sent += 1
    }
}
