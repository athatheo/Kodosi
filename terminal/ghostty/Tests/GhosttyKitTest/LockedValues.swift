import Synchronization

final class LockedValues<Value: Sendable>: Sendable {
    private let storage = Mutex<[Value]>([])

    var values: [Value] {
        storage.withLock { $0 }
    }

    func append(_ value: Value) {
        storage.withLock { $0.append(value) }
    }
}

extension LockedValues where Value: Equatable {
    /// The value appended last after the first `count`, once it is `expected` or after a few
    /// seconds, for values that another thread appends later.
    func last(after count: Int, awaiting expected: Value) async -> Value? {
        var latest: Value?
        for _ in 0 ..< 250 {
            latest = values.dropFirst(count).last
            if latest == expected { break }
            try? await Task.sleep(for: .milliseconds(20))
        }
        return latest
    }
}
