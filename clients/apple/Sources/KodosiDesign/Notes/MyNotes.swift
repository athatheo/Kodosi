import Dispatch
import KodosiBridge
import SwiftUI

@MainActor
@Observable
public final class MyNotes {
    public private(set) var raised = false
    @ObservationIgnored private let link: NotesLink
    @ObservationIgnored private var page: NotesPage?
    // A `WebPage` attaches to one view at a time.
    @ObservationIgnored private var held = false
    @ObservationIgnored private var lowered: ContinuousClock.Instant?
    @ObservationIgnored private let pressure = DispatchSource.makeMemoryPressureSource(eventMask: [.warning, .critical], queue: .main)

    public init(commands: CommandSink) {
        link = NotesLink(commands: commands)
        link.onFrame = { [weak self] frame in self?.page?.deliver(frame) }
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
        if held {
            page?.show()
        }
    }

    public func lower() {
        guard raised else { return }
        raised = false
        lowered = .now
        page?.hide()
    }

    public func release() {
        raised = false
        held = false
        page?.close()
        page = nil
    }

    public func renewAfterLoss() {
        page?.reopen()
    }

    /// The page owns a WebKit process. One that just went down still sends what it holds.
    private func yieldMemory() {
        guard !raised, !held, let lowered, lowered.duration(to: .now) > .seconds(2) else { return }
        page?.close()
        page = nil
    }

    func enter(look: [String: String], scale: Double) -> NotesPage {
        let entered: NotesPage
        if let page, !held {
            page.restyle(look)
            page.rescale(scale)
            entered = page
        } else {
            page?.close()
            entered = NotesPage(look: look, scale: scale, post: { [link] in link.send($0) }, close: { [weak self] in self?.lower() })
            page = entered
        }
        held = true
        if raised {
            entered.show()
        }
        return entered
    }

    func leave(_ left: NotesPage) {
        if page === left {
            held = false
        }
    }
}
