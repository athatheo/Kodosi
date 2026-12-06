import Dispatch
import KodosiBridge
import SwiftUI

@MainActor
@Observable
public final class MyNotes {
    public private(set) var raised = false
    public private(set) var notebook: UInt64?
    #if os(macOS)
        public var promptToSend: String?
    #endif
    @ObservationIgnored private let link: NotesLink
    @ObservationIgnored private var page: NotesPage?
    // A `WebPage` attaches to one view at a time.
    @ObservationIgnored private var held = false
    @ObservationIgnored private var lowered: ContinuousClock.Instant?
    @ObservationIgnored private let pressure = DispatchSource.makeMemoryPressureSource(eventMask: [.warning, .critical], queue: .main)

    public init(commands: CommandSink) {
        link = NotesLink(commands: commands)
        link.onFrame = { [weak self] frame in self?.page?.deliver(frame) }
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
        if held {
            page?.show()
        }
    }

    public func lower() {
        guard raised else { return }
        raised = false
        #if os(macOS)
            promptToSend = nil
        #endif
        lowered = .now
        page?.hide()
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
        #if os(macOS)
            promptToSend = nil
        #endif
        held = false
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
        page?.close()
        page = nil
    }

    func enter(look: [String: String], scale: Double) -> NotesPage? {
        guard let notebook else { return nil }
        let entered: NotesPage
        if let page, !held {
            page.restyle(look)
            page.rescale(scale)
            entered = page
        } else {
            page?.close()
            entered = NotesPage(
                look: look, scale: scale, post: { [link] in link.send($0, to: notebook) }, close: { [weak self] in self?.lower() },
            )
            #if os(macOS)
                entered.choosePrompt = { [weak self, weak entered] text in
                    guard let self, raised, held, page === entered, promptToSend == nil else { return }
                    promptToSend = text
                }
            #endif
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
