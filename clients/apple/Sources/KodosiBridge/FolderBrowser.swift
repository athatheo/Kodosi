import Foundation
import Observation

@MainActor
@Observable
public final class FolderBrowser {
    public let launcher: LauncherState
    public private(set) var listing: FolderList?
    public private(set) var previousChild: String?
    public private(set) var failure: String?
    private var request: UUID?

    public var loading: Bool { request != nil }

    public init(launcher: LauncherState) {
        self.launcher = launcher
    }

    public func showRecents() {
        request = nil
        listing = nil
        previousChild = nil
        failure = nil
    }

    public func open(_ path: String? = nil, startWithRecents: Bool = false) async {
        let id = UUID()
        request = id
        failure = nil
        defer {
            if request == id { request = nil }
        }
        do {
            let next = try await launcher.folders(at: path)
            guard request == id, !Task.isCancelled else { return }
            if startWithRecents, !next.recent.isEmpty { return }
            previousChild = listing.flatMap { $0.parent == next.path ? HostPath.folderName($0.path) : nil }
            listing = next
        } catch is CancellationError {
            return
        } catch {
            guard request == id, !Task.isCancelled else { return }
            failure = error.localizedDescription
        }
    }
}
