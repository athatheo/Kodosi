import Foundation
import KodosiBridge
import Synchronization

public final class TerminalConnectionToken: Sendable {
    enum Attachment {
        case connect
        case refresh
    }

    private struct State {
        var active = true
        var inputViews: Set<UUID> = []
        var surface: UInt64 = 0
        var restored = false
    }

    private static let generation = Mutex<UInt64>(0)

    private let state = Mutex(State())
    public let subscriptionId: String
    public let subscriptionGeneration: UInt64

    public init() {
        subscriptionId = UUIDv7.generate()
        subscriptionGeneration = Self.nextGeneration()
    }

    public var isActive: Bool {
        state.withLock { $0.active }
    }

    public var canSendInput: Bool {
        state.withLock { $0.active && $0.restored && !$0.inputViews.isEmpty }
    }

    func attach(_ generation: UInt64) -> Attachment? {
        state.withLock {
            guard $0.active, generation > $0.surface else { return nil }
            let first = $0.surface == 0
            $0.surface = generation
            $0.restored = false
            return first ? .connect : .refresh
        }
    }

    func restored(_ generation: UInt64) -> Bool {
        state.withLock {
            guard $0.active, generation != 0, $0.surface == generation else { return false }
            $0.restored = true
            return true
        }
    }

    public func setInputAllowed(_ allowed: Bool, by view: UUID) {
        state.withLock {
            if allowed {
                $0.inputViews.insert(view)
            } else {
                $0.inputViews.remove(view)
            }
        }
    }

    @discardableResult
    public func deactivate() -> Bool {
        state.withLock {
            let wasActive = $0.active
            $0.active = false
            return wasActive
        }
    }

    private static func nextGeneration() -> UInt64 {
        generation.withLock {
            precondition($0 < UInt64.max, "terminal subscription generation exhausted")
            $0 += 1
            return $0
        }
    }
}
