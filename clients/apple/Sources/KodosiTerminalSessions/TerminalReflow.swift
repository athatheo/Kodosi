import Foundation
import Observation

/// A restored terminal can have the dimensions of another device. Cover a large
/// reflow only until the requested grid arrives and Ghostty gets a draw turn.
@MainActor
@Observable
public final class TerminalReflow {
    private struct Grid: Equatable {
        let columns: UInt16
        let rows: UInt16

        func differsWidely(from other: Self) -> Bool {
            abs(Int(columns) - Int(other.columns)) >= max(8, Int(other.columns) / 5) ||
                abs(Int(rows) - Int(other.rows)) >= max(5, Int(other.rows) / 3)
        }
    }

    @ObservationIgnored private var shown: Grid?
    @ObservationIgnored private var target: Grid?
    @ObservationIgnored private var limit: ContinuousClock.Instant?
    @ObservationIgnored private var reveal: Task<Void, Never>?
    private(set) var revealAt: ContinuousClock.Instant?
    public var waiting: Bool { revealAt != nil }

    func received(columns: UInt16, rows: UInt16, at now: ContinuousClock.Instant = .now) {
        let grid = Grid(columns: columns, rows: rows)
        shown = grid
        guard target == grid else { return }
        target = nil
        if let limit {
            schedule(min(limit, now + .milliseconds(32)))
        }
    }

    func requested(columns: UInt16, rows: UInt16, at now: ContinuousClock.Instant = .now) {
        guard let shown else { return }
        let grid = Grid(columns: columns, rows: rows)
        guard grid != shown else {
            if target != nil { cancel() }
            return
        }
        // A slow drag can send more requests than the host can answer. Give
        // the whole transition one deadline, including the final draw.
        if let limit {
            target = grid
            schedule(limit)
            return
        }
        guard grid.differsWidely(from: shown) else {
            target = nil
            return
        }
        // After a timeout keep nearby changes live until the host catches up.
        let previous = target
        target = grid
        if let previous, !grid.differsWidely(from: previous) { return }
        let deadline = now + .milliseconds(220)
        limit = deadline
        schedule(deadline)
    }

    func cancel() {
        target = nil
        finish()
    }

    func revealIfDue(at now: ContinuousClock.Instant) {
        guard let revealAt, now >= revealAt else { return }
        finish()
    }

    private func finish() {
        reveal?.cancel()
        reveal = nil
        revealAt = nil
        limit = nil
    }

    private func schedule(_ deadline: ContinuousClock.Instant) {
        guard revealAt != deadline else { return }
        revealAt = deadline
        reveal?.cancel()
        reveal = Task { [weak self] in
            do {
                try await Task.sleep(until: deadline)
                self?.revealIfDue(at: .now)
            } catch {}
        }
    }
}
