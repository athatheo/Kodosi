import Foundation
import KodosiBridge
import Observation

/// Reads an answer or a thought while the agent writes it. Each new word costs a reading of the last
/// blocks only, and SwiftUI is told only when a block starts or ends: the block that grows goes
/// straight to the `LiveTextView` that draws it.
@MainActor
@Observable
final class LiveReading {
    private struct Source {
        let writing: ChatWriting
        let folder: String?
        let shown: [String]
    }

    @ObservationIgnored private var source: Source?
    @ObservationIgnored private var visible = true
    @ObservationIgnored private var awaitingChange = false
    @ObservationIgnored private var watch = 0
    @ObservationIgnored private var rewritten = 0
    @ObservationIgnored private var from = 0
    @ObservationIgnored private var drawn = 0
    @ObservationIgnored private var settled = 0
    @ObservationIgnored private var read: [ProseBlock] = []
    @ObservationIgnored private var trackingCopy = false
    @ObservationIgnored private var rows: [ProseBlock] = []
    @ObservationIgnored private let pages = NSHashTable<LiveTextView>.weakObjects()
    @ObservationIgnored private var toldTable: ContinuousClock.Instant?
    @ObservationIgnored private var tableDue: Task<Void, Never>?

    /// SwiftUI lays out a whole table again for each new cell, so a table that grows is told at this pace.
    private static let tablePace = Duration.milliseconds(250)

    /// The blocks for SwiftUI to draw. The last one comes without its words when a page draws them.
    func rows(of writing: ChatWriting, folder: String?, shown: [String]) -> [ProseBlock] {
        resume(of: writing, folder: folder, shown: shown, tells: false)
        access(keyPath: \.rows)
        return rows
    }

    func resume(of writing: ChatWriting, folder: String?, shown: [String], tells: Bool = true) {
        guard source?.writing !== writing || source?.folder != folder || source?.shown != shown else { return }
        watch &+= 1
        awaitingChange = false
        source = Source(writing: writing, folder: folder, shown: shown)
        rewritten = writing.rewritten
        start()
        if tells {
            grew()
        } else {
            readMore(tells: false)
        }
        follow()
    }

    func setVisible(_ visible: Bool) {
        guard self.visible != visible else { return }
        self.visible = visible
        if visible {
            grew()
            follow()
        } else {
            cancelTable()
        }
    }

    func stop() {
        watch &+= 1
        source = nil
        cancelTable()
    }

    private func cancelTable() {
        tableDue?.cancel()
        tableDue = nil
    }

    var blocks: [ProseBlock] {
        read
    }

    func block(at row: Int) -> ProseBlock? {
        row == read.count - 1 ? read[row] : nil
    }

    func code(at row: Int) -> String? {
        guard case let .code(_, text) = block(at: row)?.body else { return nil }
        trackingCopy = true
        access(keyPath: \.read)
        return text
    }

    func add(_ page: LiveTextView) {
        pages.add(page)
    }

    func remove(_ page: LiveTextView) {
        pages.remove(page)
    }

    private func start() {
        from = 0
        drawn = 0
        settled = 0
        read = []
        rows = []
        toldTable = nil
        cancelTable()
    }

    private func follow() {
        guard visible, !awaitingChange, let writing = source?.writing else { return }
        awaitingChange = true
        let mine = watch
        withObservationTracking {
            _ = writing.text
            _ = writing.rewritten
        } onChange: { [weak self] in
            Task { @MainActor [weak self] in
                guard let self, watch == mine else { return }
                awaitingChange = false
                guard visible else { return }
                grew()
                follow()
            }
        }
    }

    private func grew() {
        guard let writing = source?.writing else { return }
        if writing.rewritten != rewritten {
            rewritten = writing.rewritten
            withMutation(keyPath: \.rows) { start() }
        }
        readMore(tells: true)
        for page in pages.allObjects {
            page.inked()
        }
    }

    private func readMore(tells: Bool) {
        guard let source else { return }
        let end = Array(source.writing.text.utf8.dropFirst(from))
        let next = ProseBlock.written(end, folder: source.folder, shown: source.shown, drawn: drawn)
        let open = settled
        // A visible Copy confirmation needs the next edit. Ordinary streaming still updates only the native page.
        if trackingCopy {
            trackingCopy = false
            withMutation(keyPath: \.read) { read.replaceSubrange(open..., with: next.blocks) }
        } else {
            read.replaceSubrange(open..., with: next.blocks)
        }
        settled += next.settled
        from += next.from
        drawn = next.drawn
        var drawnNow = read[open...]
        if let last = drawnNow.last, last.inked {
            drawnNow[drawnNow.endIndex - 1] = last.hollow
        }
        guard rows.count < open || !rows[open...].elementsEqual(drawnNow) else { return }
        if tells, onlyTableGrew(from: open, to: drawnNow), waitsForTablePace() {
            return
        }
        if tells {
            withMutation(keyPath: \.rows) { rows.replaceSubrange(min(open, rows.count)..., with: drawnNow) }
        } else {
            rows.replaceSubrange(min(open, rows.count)..., with: drawnNow)
        }
    }
}

private extension LiveReading {
    func onlyTableGrew(from open: Int, to next: ArraySlice<ProseBlock>) -> Bool {
        guard rows.count == open + next.count, case .table? = next.last?.body else { return false }
        return rows[open...].dropLast().elementsEqual(next.dropLast())
    }

    func waitsForTablePace() -> Bool {
        let now = ContinuousClock.now
        guard let told = toldTable, now - told < Self.tablePace else {
            toldTable = now
            return false
        }
        if tableDue == nil {
            let mine = watch
            tableDue = Task { [weak self] in
                try? await Task.sleep(until: told + Self.tablePace, clock: .continuous)
                guard let self, !Task.isCancelled else { return }
                tableDue = nil
                if watch == mine {
                    readMore(tells: true)
                }
            }
        }
        return true
    }
}

extension ProseBlock {
    var inked: Bool {
        switch body {
        case .text, .heading, .code: true
        case .table, .rule: false
        }
    }

    var hollow: ProseBlock {
        switch body {
        case .text: ProseBlock(body: .text([]), lists: lists, quote: quote, mark: mark)
        case let .heading(level, _): ProseBlock(body: .heading(level: level, []), lists: lists, quote: quote, mark: mark)
        case let .code(language, _): ProseBlock(body: .code(language: language, text: ""), lists: lists, quote: quote, mark: mark)
        case .table, .rule: self
        }
    }
}
