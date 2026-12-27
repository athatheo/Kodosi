import Foundation
import KodosiKit

/// Why the runtime did not do something.
public enum RuntimeError: LocalizedError, Equatable {
    case unavailable
    case rejected(Int32)
    case invalidResponse(String)
    case operation(String)
    case accountChanged
    /// The runtime stopped before it answered.
    case stopped
    /// The person said No themselves.
    case declined(String)
    case notSent(String)
    /// Kodosi asks again by itself.
    case refresh(String)
    /// The request timed out. The outcome is unknown.
    case timedOut(String)

    /// What the runtime says of a request that failed.
    init(_ event: RuntimeEvent) {
        let message = event.string("message") ?? String(localized: "That did not work.", bundle: .module)
        self = switch event.string("cause") {
        case "declined": .declined(message)
        case "notSent": .notSent(message)
        case "refresh": .refresh(message)
        case "timedOut": .timedOut(message)
        default: .operation(message)
        }
    }

    public var errorDescription: String? {
        switch self {
        case .unavailable: String(localized: "Kodosi is not ready.", bundle: .module)
        case let .rejected(code): Self.words(for: code)
        case let .invalidResponse(message), let .operation(message), let .declined(message), let .notSent(message), let .refresh(message),
             let .timedOut(message): message
        case .stopped: String(localized: "Kodosi cannot tell if that worked. Check before you try again.", bundle: .module)
        case .accountChanged: String(localized: "Your account changed before that finished.", bundle: .module)
        }
    }

    /// The person gave it up themselves, or Kodosi asks again by itself.
    static func isSilent(_ error: any Error) -> Bool {
        switch error {
        case is CancellationError, RuntimeError.declined, RuntimeError.refresh: true
        default: false
        }
    }

    /// Nobody waits for the answer any more.
    public static func gaveUp(_ error: any Error) -> Bool {
        [.accountChanged, .stopped].contains(error as? RuntimeError)
    }

    public static func words(for code: Int32) -> String {
        var words = [CChar](repeating: 0, count: Int(KODOSI_FAILURE_WORDS_BYTES))
        _ = kodosi_failure_words(code, &words, UInt(words.count))
        return String(runtime: words)
    }
}
