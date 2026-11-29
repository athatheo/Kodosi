#if os(macOS)
    import AppKit
#endif
import KodosiBridge
import SwiftUI

/// The person's page of notes in this app. The page stays for a while after it is lowered, so that
/// it is back at once, and then goes, because it owns a WebKit process.
@MainActor
@Observable
public final class MyNotes {
    public enum Frame: String, Sendable {
        /// The page lies over the app, which shows around it.
        case desk
        /// The page is the whole view.
        case fill
    }

    private static let kept = Duration.seconds(300)
    /// The page goes down by itself, in this time.
    private static let fall = Duration.milliseconds(200)

    public private(set) var raised = false
    public private(set) var falling = false
    public private(set) var frame = Frame.desk
    @ObservationIgnored private let link: NotesLink
    @ObservationIgnored private var page: NotesPage?
    /// A view shows the page. A `WebPage` attaches to one view at a time.
    @ObservationIgnored private var held = false
    @ObservationIgnored private var leaving: Task<Void, Never>?

    public init(commands: CommandSink) {
        link = NotesLink(commands: commands)
        link.onFrame = { [weak self] frame in self?.page?.deliver(frame) }
    }

    public var inSight: Bool {
        raised || falling
    }

    public func receive(_ event: RuntimeEvent) {
        link.receive(event)
    }

    public func raise(_ frame: Frame) {
        guard !raised else { return }
        leaving?.cancel()
        leaving = nil
        self.frame = frame
        raised = true
        falling = false
        if held, page?.frame == frame {
            page?.show()
        }
    }

    public func lower() {
        guard raised else { return }
        raised = false
        falling = true
        page?.hide()
        leaving = Task { [weak self] in
            try? await Task.sleep(for: Self.fall)
            guard !Task.isCancelled else { return }
            self?.falling = false
            try? await Task.sleep(for: Self.kept)
            guard !Task.isCancelled else { return }
            self?.release()
        }
    }

    public func release() {
        leaving?.cancel()
        leaving = nil
        raised = false
        falling = false
        held = false
        page?.close()
        page = nil
    }

    /// Events of the runtime were lost, and answers of the notebook may be among them.
    public func renewAfterLoss() {
        page?.reopen()
    }

    func enter(look: [String: String], scale: Double) -> NotesPage {
        let entered: NotesPage
        if let page, !held, page.frame == frame {
            page.restyle(look)
            page.rescale(scale)
            entered = page
        } else {
            page?.close()
            entered = NotesPage(frame: frame, look: look, scale: scale, post: { [link] in link.send($0) }, close: { [weak self] in self?.lower() })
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

#if os(macOS)
    public extension MyNotes {
        /// The page has the keyboard, so it takes the key itself.
        func hears(_ event: NSEvent) -> Bool {
            guard raised, page?.ready == true, let window = event.window, let view = window.contentView?.notesWebView,
                  let holder = window.firstResponder as? NSView
            else { return false }
            return holder.isDescendant(of: view)
        }
    }
#endif
