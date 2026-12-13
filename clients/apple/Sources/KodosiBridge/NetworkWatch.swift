import Network

@MainActor
public final class NetworkWatch {
    private let paths: Task<Void, Never>

    public init(onChange: @escaping @MainActor () -> Void) {
        paths = Task(name: "Network paths") {
            var known: NWPath?
            var settling: Task<Void, Never>?
            for await path in NWPathMonitor() {
                let previous = known
                known = path
                guard let previous, previous != path else { continue }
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
        paths.cancel()
    }
}
