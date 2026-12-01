import Network

/// Monitors iOS network path changes via `NWPathMonitor` and notifies the runtime, which cannot
/// observe interface transitions directly on iOS.
@MainActor
final class NetworkWatch {
    private var paths: Task<Void, Never>?

    func start(onChange: @escaping @MainActor () -> Void) {
        paths = Task(name: "Network paths") {
            var known: String?
            var settling: Task<Void, Never>?
            for await path in NWPathMonitor() {
                let route = Self.route(of: path)
                let changed = known.map { $0 != route } ?? false
                known = route
                guard changed else { continue }
                settling?.cancel()
                settling = Task {
                    try? await Task.sleep(for: .seconds(1))
                    guard !Task.isCancelled else { return }
                    onChange()
                }
            }
            settling?.cancel()
        }
    }

    isolated deinit {
        paths?.cancel()
    }

    private nonisolated static func route(of path: NWPath) -> String {
        ([String(describing: path.status)] + path.availableInterfaces.map(\.name)).joined(separator: " ")
    }
}
