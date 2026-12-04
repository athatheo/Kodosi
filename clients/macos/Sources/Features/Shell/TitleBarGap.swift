import AppKit
import SwiftUI

extension View {
    func titleBarGap() -> some View {
        modifier(TitleBarGap())
    }

    func titleBarDrag() -> some View {
        background(TitleBarHost())
    }
}

private struct TitleBarGap: ViewModifier {
    @Environment(\.appWindow) private var window
    @State private var id = UUID()

    func body(content: Content) -> some View {
        content
            .onGeometryChange(for: CGRect.self) { $0.frame(in: .global) } action: { TitleBarDrags.setGap(id, (window, $0)) }
            .onDisappear { TitleBarDrags.setGap(id, nil) }
    }
}

private struct TitleBarHost: NSViewRepresentable {
    func makeNSView(context _: Context) -> TitleBarHostView {
        TitleBarHostView()
    }

    func updateNSView(_ view: TitleBarHostView, context _: Context) {
        view.attach(to: view.window)
    }
}

private final class TitleBarHostView: NSView {
    private let responder = TitleBarDragResponder()

    override var acceptsFirstResponder: Bool {
        false
    }

    override var canBecomeKeyView: Bool {
        false
    }

    override func hitTest(_: NSPoint) -> NSView? {
        nil
    }

    override func viewWillMove(toWindow newWindow: NSWindow?) {
        if newWindow !== window {
            responder.detach()
        }
        super.viewWillMove(toWindow: newWindow)
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        attach(to: window)
    }

    func attach(to window: NSWindow?) {
        guard let window, AppWindow(window) != nil else {
            responder.detach()
            return
        }
        TitleBarDrags.ensureMonitor()
        responder.attach(to: window)
    }
}

/// Hidden-title-bar SwiftUI windows duplicate WindowServer's drag with AppKit's client drag, which
/// aborts AppKit's move tracking and triggers mid-drag screen-layout jumps. Turning off `isMovable`
/// removes both automatic paths so this responder (plus the inactive-window monitor) is the sole owner.
private final class TitleBarDragResponder: NSResponder {
    private weak var attachedWindow: NSWindow?

    func attach(to window: NSWindow) {
        if attachedWindow !== window {
            detach()
        }
        if window.isMovable {
            window.isMovable = false
        }
        attachedWindow = window
        guard !isInResponderChain(of: window) else { return }
        nextResponder = window.nextResponder
        window.nextResponder = self
    }

    func detach() {
        if let window = attachedWindow {
            var previous: NSResponder = window
            while let current = previous.nextResponder {
                if current === self {
                    previous.nextResponder = nextResponder
                    break
                }
                previous = current
            }
        }
        nextResponder = nil
        attachedWindow = nil
    }

    private func isInResponderChain(of window: NSWindow) -> Bool {
        var current = window.nextResponder
        while let responder = current {
            if responder === self {
                return true
            }
            current = responder.nextResponder
        }
        return false
    }

    override func mouseDown(with event: NSEvent) {
        guard let window = attachedWindow,
              !event.modifierFlags.contains(.control),
              TitleBarDrags.inDragZone(event, in: window)
        else {
            super.mouseDown(with: event)
            return
        }
        if event.clickCount == 2 {
            window.titleBarDoubleClicked()
        } else if event.clickCount == 1 {
            TitleBarDrags.startDrag(event, in: window)
        } else {
            super.mouseDown(with: event)
        }
    }
}

private enum TitleBarDrags {
    private static var gaps: [UUID: (window: AppWindow, frame: CGRect)] = [:]
    private static var watching: Any?
    private static var lastDragEventNumber: Int?

    static func setGap(_ id: UUID, _ gap: (AppWindow, CGRect)?) {
        gaps[id] = gap
    }

    static func ensureMonitor() {
        guard watching == nil else { return }
        // AppKit drops clicks on a non-key window when the hit view refuses first mouse, so those
        // clicks never reach the responder chain; start the drag here and let the event still activate.
        watching = NSEvent.addLocalMonitorForEvents(matching: .leftMouseDown) { event in
            MainActor.assumeIsolated { handleFirstMouse(event) }
            return event
        }
    }

    static func inDragZone(_ event: NSEvent, in window: NSWindow) -> Bool {
        guard !window.styleMask.contains(.fullScreen) else { return false }
        if event.locationInWindow.y > window.contentLayoutRect.maxY {
            return true
        }
        return inTopGap(event, in: window)
    }

    static func startDrag(_ event: NSEvent, in window: NSWindow) {
        // Ignore stale mouse-down events re-dispatched by a failed gesture recognizer after mouse-up.
        guard NSEvent.pressedMouseButtons & 1 != 0, lastDragEventNumber != event.eventNumber else { return }
        lastDragEventNumber = event.eventNumber
        window.performDrag(with: event)
    }

    private static func inTopGap(_ event: NSEvent, in window: NSWindow) -> Bool {
        guard let owner = AppWindow(window), let content = window.contentView else { return false }
        let local = content.convert(event.locationInWindow, from: nil)
        let point = CGPoint(x: local.x, y: content.isFlipped ? local.y : content.bounds.height - local.y)
        return gaps.values.contains { $0.window == owner && $0.frame.minY < Metrics.titleBarHeight && $0.frame.contains(point) }
    }

    private static func handleFirstMouse(_ event: NSEvent) {
        guard let window = event.window,
              AppWindow(window) != nil,
              !window.isKeyWindow,
              NSApp.modalWindow == nil || NSApp.modalWindow === window,
              event.clickCount == 1,
              !event.modifierFlags.contains(.control),
              inDragZone(event, in: window),
              let content = window.contentView,
              let hit = content.superview?.hitTest(event.locationInWindow),
              hit.isDescendant(of: content),
              !hit.acceptsFirstMouse(for: event)
        else { return }
        startDrag(event, in: window)
    }
}
