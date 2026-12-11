import Foundation
import KodosiBridge
import KodosiKit

/// Presence and lifecycle describe current state. A newer state supersedes an unanswered request.
final class ActivityReport {
    private let operation: String
    private var reported: String?
    private var pending: String?
    private var task: Task<Void, Never>?

    init(_ operation: String) {
        self.operation = operation
    }

    func reset() {
        task?.cancel()
        task = nil
        pending = nil
        reported = nil
    }

    func report(
        _ state: String, via commands: CommandSink,
        prepare: @escaping @MainActor () async -> Void = {},
        finished: @escaping @MainActor () -> Void = {},
    ) {
        guard state != reported, state != pending else { return }
        reset()
        pending = state
        task = Task.immediate { [weak self, operation] in
            await prepare()
            var delay = Duration.milliseconds(50)
            while !Task.isCancelled, self != nil {
                do {
                    _ = try await commands.request(operation, ["state": .string(state)])
                    guard !Task.isCancelled else { return }
                    self?.reported = state
                    break
                } catch let error as RuntimeError where error == .rejected(Int32(KODOSI_FFI_BUSY)) || error == .timedOut || error == .unavailable {
                    try? await Task.sleep(for: delay)
                    delay = min(delay * 2, .seconds(2))
                } catch {
                    break
                }
            }
            guard !Task.isCancelled else { return }
            self?.pending = nil
            self?.task = nil
            finished()
        }
    }
}
