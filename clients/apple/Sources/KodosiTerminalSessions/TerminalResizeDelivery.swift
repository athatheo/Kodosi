import Foundation
import KodosiBridge

@MainActor
final class ResizeDeliveryState {
    private var latest: TerminalResizeIdentity?
    private var pendingUntil: SuspendingClock.Instant?

    func begin(_ request: TerminalResizeIdentity) -> Bool {
        let now = SuspendingClock.now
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
