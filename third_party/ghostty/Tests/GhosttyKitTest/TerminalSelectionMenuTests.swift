import AppKit
import GhosttyKit
@testable import GhosttyTerminal
import Testing

@MainActor
@Suite(.serialized)
struct TerminalSelectionMenuTests {
    @Test
    func `captured control click remains terminal input rather than a menu`() throws {
        let session = InMemoryTerminalSession(write: { _ in }, resize: { _, _ in })
        let controller = TerminalController()
        let view = AppTerminalView(frame: NSRect(x: 0, y: 0, width: 640, height: 240))
        let window = NSWindow(contentRect: view.frame, styleMask: [.titled], backing: .buffered, defer: false)
        view.controller = controller
        view.configuration = .init(session: session)
        window.contentView = view
        defer {
            view.tearDownSurface()
            window.contentView = nil
        }
        #expect(session.receive(Data("\u{1B}[?1000h\u{1B}[?1006h".utf8)))
        session.waitForPendingOutput()
        #expect(view.surface?.isMouseCaptured == true)
        let event = try #require(NSEvent.mouseEvent(
            with: .leftMouseDown, location: NSPoint(x: 20, y: 20), modifierFlags: [.control], timestamp: 1,
            windowNumber: window.windowNumber, context: nil, eventNumber: 1, clickCount: 1, pressure: 1
        ))
        #expect(view.menu(for: event) == nil)
    }
}
