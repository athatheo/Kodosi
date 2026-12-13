import Foundation
import KodosiBridge

/// The most recent grid supersedes every earlier request, even when the
/// host finishes an older resize after the user has changed the window again.
@MainActor
final class ResizeDeliveryState {
    private var latest: TerminalResizeIdentity?
    /// A matching acknowledgement removes the lease but keeps the applied size.
    private var pendingUntil: SuspendingClock.Instant?

    func begin(_ request: TerminalResizeIdentity, at now: SuspendingClock.Instant = .now) -> Bool {
        if let latest, latest.hasSameTarget(as: request),
           pendingUntil.map({ now < $0 }) ?? true
        {
            return false
        }
        latest = request
        pendingUntil = now + .seconds(5)
        return true
    }

    func apply(_ result: TerminalResizeIdentity) -> Bool {
        guard pendingUntil != nil, latest == result else { return false }
        pendingUntil = nil
        return true
    }

    @discardableResult
    func reject(_ result: TerminalResizeIdentity) -> Bool {
        guard pendingUntil != nil, latest == result else { return false }
        reset()
        return true
    }

    func reset() {
        pendingUntil = nil
        latest = nil
    }
}

private extension TerminalResizeIdentity {
    func hasSameTarget(as other: Self) -> Bool {
        expectedRuntimeIncarnationId == other.expectedRuntimeIncarnationId &&
            subscriptionId == other.subscriptionId && subscriptionGeneration == other.subscriptionGeneration &&
            surfaceGeneration == other.surfaceGeneration && cols == other.cols && rows == other.rows &&
            widthPixels == other.widthPixels && heightPixels == other.heightPixels &&
            cellWidthPixels == other.cellWidthPixels && cellHeightPixels == other.cellHeightPixels
    }
}
