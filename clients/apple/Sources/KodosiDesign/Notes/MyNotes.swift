import Dispatch
import KodosiBridge
import SwiftUI

@MainActor
@Observable
public final class MyNotes {
    public private(set) var raised = false
    public private(set) var notebook: UInt64?
    @ObservationIgnored private let link: NotesLink
    @ObservationIgnored private var page: NotesPage?
    @ObservationIgnored private var finishing: [NotesPage] = []
    // A `WebPage` attaches to one view at a time.
    @ObservationIgnored private var held = false
    @ObservationIgnored private var lowered: ContinuousClock.Instant?
    @ObservationIgnored private let pressure = DispatchSource.makeMemoryPressureSource(eventMask: [.warning, .critical], queue: .main)

    public init(commands: CommandSink) {
        link = NotesLink(commands: commands)
        link.onFrame = { [weak self] frame in
            guard let self else { return }
            page?.deliver(frame)
            for previous in finishing {
                previous.deliver(frame)
            }
        }
        link.onNotebook = { [weak self] notebook in self?.turn(to: notebook) }
        pressure.setEventHandler { [weak self] in
            MainActor.assumeIsolated { self?.yieldMemory() }
        }
        pressure.resume()
    }

    isolated deinit {
        pressure.cancel()
    }

    public func receive(_ event: RuntimeEvent) {
        link.receive(event)
    }

    public func raise() {
        guard !raised else { return }
        raised = true
    }

    public func lower() {
        guard raised else { return }
        raised = false
        lowered = .now
        page?.watch(false)
    }

    public func release() {
        turn(to: nil)
    }

    /// Puts the words at the end of today's page.
    public func add(_ words: String) {
        guard let notebook else { return }
        let day = Date.now.formatted(Date.ISO8601FormatStyle(timeZone: .current).year().month().day())
        guard let frame = try? JSONEncoder().encode(["type": "add", "day": day, "text": words]) else { return }
        link.send(String(decoding: frame, as: UTF8.self), to: notebook)
    }

    private func turn(to named: UInt64?) {
        guard named != notebook else { return }
        held = false
        for previous in finishing {
            previous.close()
        }
        finishing.removeAll()
        page?.close()
        page = nil
        notebook = named
        if named == nil {
            raised = false
        }
    }

    public func renewAfterLoss() {
        page?.reopen()
    }

    /// The page owns a WebKit process. One that just went down still sends what it holds.
    private func yieldMemory() {
        guard !raised, !held, let lowered, lowered.duration(to: .now) > .seconds(2) else { return }
        finishPreviousPage()
    }

    /// A sheet can hand the notebook to another view before disappearing.
    /// The old page still needs replies for its last edits, including rebases.
    private func finishPreviousPage() {
        guard let previous = page else { return }
        page = nil
        finishing.append(previous)
        previous.finish { [weak self, weak previous] in
            previous?.close()
            self?.finishing.removeAll { $0 === previous }
        }
    }

    func enter(
        look: [String: String],
        scale: Double,
        targets: [NotesTarget] = [],
        onSend: ((String, NotesSharePayload) async -> Bool)? = nil,
        onShare: ((NotesSharePayload) -> Void)? = nil,
        onOpenUrl: ((URL) -> Void)? = nil,
    ) -> NotesPage? {
        guard let notebook else { return nil }
        let entered: NotesPage
        if let page, !held {
            page.restyle(look)
            page.rescale(scale)
            page.setTargets(targets)
            page.updateHandlers(onSend: onSend, onShare: onShare, onOpenUrl: onOpenUrl)
            entered = page
        } else {
            finishPreviousPage()
            entered = NotesPage(
                look: look,
                scale: scale,
                targets: targets,
                post: { [link] in link.send($0, to: notebook) },
                close: { [weak self] in self?.lower() },
                onSend: onSend,
                onShare: onShare,
                onOpenUrl: onOpenUrl,
            )
            page = entered
        }
        held = true
        return entered
    }

    func leave(_ left: NotesPage) {
        if page === left {
            held = false
        }
    }
}
