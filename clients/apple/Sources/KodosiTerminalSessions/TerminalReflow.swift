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
    }

    @ObservationIgnored private var shown: Grid?
    @ObservationIgnored private var target: Grid?
    @ObservationIgnored private var reveal: Task<Void, Never>?
    public private(set) var waiting = false

    func received(columns: UInt16, rows: UInt16) {
        let grid = Grid(columns: columns, rows: rows)
        shown = grid
        guard target == grid else { return }
        target = nil
        revealAfter(.milliseconds(32))
    }

    func requested(columns: UInt16, rows: UInt16) {
        guard let shown else { return }
        let grid = Grid(columns: columns, rows: rows)
        guard grid != shown else {
            cancel()
            return
        }
        // A one-cell change or a gradual window drag should stay live.
        guard waiting || abs(Int(columns) - Int(shown.columns)) >= max(8, Int(shown.columns) / 5)
            || abs(Int(rows) - Int(shown.rows)) >= max(5, Int(shown.rows) / 3)
        else { return }
        target = grid
        waiting = true
        revealAfter(.milliseconds(220))
    }

    func cancel() {
        reveal?.cancel()
        reveal = nil
        target = nil
        waiting = false
    }

    private func revealAfter(_ delay: Duration) {
        reveal?.cancel()
        reveal = Task { [weak self] in
            try? await Task.sleep(for: delay)
            guard !Task.isCancelled else { return }
            self?.cancel()
        }
    }
}
