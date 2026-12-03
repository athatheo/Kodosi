import AppKit
import SwiftUI

extension View {
    func titleBarGap() -> some View {
        modifier(TitleBarGap())
    }
}

private struct TitleBarGap: ViewModifier {
    @Environment(\.appWindow) private var window
    @State private var id = UUID()

    func body(content: Content) -> some View {
        content
            .onGeometryChange(for: CGRect.self) { $0.frame(in: .global) } action: { TitleBarGaps.set(id, (window, $0)) }
            .onDisappear { TitleBarGaps.set(id, nil) }
    }
}

private enum TitleBarGaps {
    private static var gaps: [UUID: (window: AppWindow, frame: CGRect)] = [:]
    private static var watching: Any?

    static func set(_ id: UUID, _ gap: (AppWindow, CGRect)?) {
        gaps[id] = gap
        guard watching == nil else { return }
        watching = NSEvent.addLocalMonitorForEvents(matching: .leftMouseDown) { event in
            MainActor.assumeIsolated { doubleClick(event) }
            return event
        }
    }

    private static func doubleClick(_ event: NSEvent) {
        guard event.clickCount == 2, let window = event.window, let owner = AppWindow(window),
              let content = window.contentView, let hit = content.superview?.hitTest(event.locationInWindow),
              hit.isDescendant(of: content)
        else { return }
        let local = content.convert(event.locationInWindow, from: nil)
        let point = CGPoint(x: local.x, y: content.isFlipped ? local.y : content.bounds.height - local.y)
        guard gaps.values.contains(where: { $0.window == owner && $0.frame.minY < Metrics.titleBarHeight && $0.frame.contains(point) })
        else { return }
        window.titleBarDoubleClicked()
    }
}
