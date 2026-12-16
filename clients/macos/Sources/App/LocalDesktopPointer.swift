import AppKit
import KodosiBridge
import KodosiDesign
import SwiftUI

final class LocalDesktopPointer {
    private struct Layout: Equatable {
        let window: CGWindowID
        let live: Bool
        let remoteWriter: Bool
        let height: CGFloat
    }

    private var observing: Task<Void, Never>?
    private var tracking: Task<Void, Never>?
    private weak var owner: DesktopControl?
    private var run: String?
    private var layout: Layout?
    private var outline: NSPanel?
    private var bar: NSPanel?
    private var directing = false
    private let visible = VisibleWindow()

    func follow(_ dependencies: AppDependencies) {
        observing = Task { [weak self, visible] in
            for await value in Observations({
                dependencies.controlledSession.map { session in
                    let control = dependencies.canvas.desktop(session)
                    return (session, control, control.state, visible.barHeight)
                }
            }) {
                guard let self else { break }
                guard let (session, control, state, _) = value, let state, let run = state.run,
                      state.phase != .stopping, let number = state.localWindow
                else {
                    if tracking != nil { hide() }
                    continue
                }
                if self.run != run || owner !== control || layout?.window != number {
                    hide()
                    self.run = run
                    owner = control
                    start(dependencies, session: session, control: control)
                }
                let next = Layout(window: number, live: state.phase == .live && state.mine,
                                  remoteWriter: state.phase == .human && !state.mine, height: visible.barHeight)
                if layout != next {
                    layout = next
                    place(next)
                }
            }
        }
    }

    func stop() {
        observing?.cancel()
        observing = nil
        hide()
    }

    private func hide() {
        tracking?.cancel()
        tracking = nil
        outline?.orderOut(nil)
        bar?.orderOut(nil)
        outline = nil
        bar = nil
        owner = nil
        run = nil
        layout = nil
        directing = false
        visible.showBar = false
        visible.barHeight = 36
    }

    private func start(_ dependencies: AppDependencies, session: RuntimeSession, control: DesktopControl) {
        let defaults = dependencies.storageBootstrap.defaults
        let tools = DesktopTools(session, store: dependencies.canvas)
        outline = panel(clickThrough: true, content: WindowOutline(session: session, control: control, visible: visible), defaults: defaults)
        bar = panel(clickThrough: false, content: WindowBar(dependencies: dependencies, tools: tools, visible: visible), defaults: defaults)
        tracking = Task { [weak self] in
            var delay = 150
            while !Task.isCancelled {
                try? await Task.sleep(for: .milliseconds(delay))
                guard !Task.isCancelled, let self, let layout else { break }
                let previous = outline?.frame
                place(layout)
                delay = previous != outline?.frame ? 32 : visible.showBar ? 150 : 400
            }
        }
    }

    private func panel(clickThrough: Bool, content: some View, defaults: UserDefaults) -> NSPanel {
        let panel = DesktopPanel(contentRect: .zero, styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: false)
        panel.ignoresMouseEvents = clickThrough
        panel.isFloatingPanel = true
        panel.becomesKeyOnlyIfNeeded = true
        panel.level = .floating
        panel.hidesOnDeactivate = false
        panel.isOpaque = false
        panel.backgroundColor = .clear
        panel.hasShadow = !clickThrough
        panel.collectionBehavior = [.transient, .ignoresCycle, .fullScreenAuxiliary]
        let host = NSHostingView(rootView: content.kodosiTheme(ground: false).defaultAppStorage(defaults))
        host.sizingOptions = []
        panel.contentView = host
        return panel
    }

    private func place(_ layout: Layout) {
        guard let outline, let bar else { return }
        let live = layout.live
        guard let (bounds, covered) = Self.bounds(layout.window, live: live),
              let screen = NSScreen.screens.first(where: { $0.frame.contains(CGPoint(x: bounds.midX, y: bounds.midY)) })
        else {
            visible.showBar = false
            if bar.isVisible { bar.orderOut(nil) }
            if outline.isVisible { outline.orderOut(nil) }
            return
        }
        if visible.covered != covered { visible.covered = covered }
        if outline.frame != bounds { outline.setFrame(bounds, display: true) }
        // The screen helper refuses covered pixels. No auxiliary window sits over a remote writer's target.
        if layout.remoteWriter {
            if outline.isVisible { outline.orderOut(nil) }
        } else if !outline.isVisible {
            outline.orderFrontRegardless()
        }
        let room = screen.visibleFrame.insetBy(dx: 6, dy: 6)
        let size = CGSize(width: min(live ? 440 : 276, room.width), height: layout.height)
        let x = min(max((live ? room.midX : bounds.midX) - size.width / 2, room.minX), room.maxX - size.width)
        let top = bounds.maxY + 5
        let bottom = bounds.minY - size.height - 5
        let above = top + size.height <= room.maxY
        let y = live ? room.maxY - size.height : above ? top : bottom >= room.minY ? bottom : room.maxY - size.height
        let frame = CGRect(origin: CGPoint(x: x, y: y), size: size)
        let show = !(layout.remoteWriter && frame.intersects(bounds))
        if visible.showBar != show { visible.showBar = show }
        guard show else {
            if bar.isVisible { bar.orderOut(nil) }
            return
        }
        if bar.frame != frame {
            bar.setFrame(frame, display: true)
            bar.invalidateShadow()
        }
        if !bar.isVisible { bar.orderFrontRegardless() }
        if live, !directing {
            if !covered.isEmpty, let main = AppWindow.main.window, main.isKeyWindow, main.frame.intersects(bounds) {
                main.orderBack(nil)
            }
            bar.makeKey()
        }
        directing = live
    }

    private static func bounds(_ number: CGWindowID, live: Bool) -> (CGRect, [CGRect])? {
        let options: CGWindowListOption = [.optionOnScreenAboveWindow, .optionIncludingWindow, .excludeDesktopElements]
        guard let windows = CGWindowListCopyWindowInfo(options, number) as? [[String: Any]],
              let top = NSScreen.screens.first?.frame.maxY else { return nil }
        var above: [CGRect] = []
        for window in windows {
            guard window[kCGWindowLayer as String] as? Int == 0,
                  let frame = window[kCGWindowBounds as String] as? NSDictionary,
                  let rect = CGRect(dictionaryRepresentation: frame), !rect.isEmpty else { continue }
            if window[kCGWindowNumber as String] as? UInt32 == number {
                guard window[kCGWindowIsOnscreen as String] as? Bool == true,
                      live || !above.contains(where: { $0.contains(rect) }) else { return nil }
                let covered = above.filter { $0.intersects(rect) }.map { $0.offsetBy(dx: -rect.minX, dy: -rect.minY) }
                return (CGRect(x: rect.minX, y: top - rect.maxY, width: rect.width, height: rect.height), covered)
            }
            above.append(rect)
        }
        return nil
    }
}

private final class DesktopPanel: NSPanel {
    override var canBecomeKey: Bool { !ignoresMouseEvents }
}

@Observable
private final class VisibleWindow {
    var covered: [CGRect] = []
    var showBar = false
    var barHeight: CGFloat = 36
}

private struct WindowBar: View {
    let dependencies: AppDependencies
    let tools: DesktopTools
    let visible: VisibleWindow

    var body: some View {
        if visible.showBar {
            DesktopPill(tools)
                .environment(\.meetingUsesMicrophone, dependencies.listener.busy)
                .fixedSize(horizontal: false, vertical: true)
                // The panel casts the shadow. Keep the SwiftUI elevation inside its silhouette.
                .clipShape(RoundedRectangle(cornerRadius: Radius.lg, style: .continuous))
                .onGeometryChange(for: CGFloat.self) { $0.size.height.rounded(.up) } action: { visible.barHeight = $0 }
        }
    }
}

private struct WindowOutline: View {
    @Environment(\.theme) private var theme
    let session: RuntimeSession
    let control: DesktopControl
    let visible: VisibleWindow

    var body: some View {
        GeometryReader { area in
            let phase = control.state?.phase
            let tint = phase == .paused ? theme.colors.caution : phase == .human ? theme.colors.inkMuted : theme.colors.accent
            ZStack {
                RoundedRectangle(cornerRadius: 13, style: .continuous)
                    .strokeBorder(tint.opacity(0.78), lineWidth: 1)
                if phase == .agent || phase == .live, let marker = control.state?.marker {
                    DesktopPointer(session: session, marker: marker, frame: marker.frame(in: area.size), directed: phase == .live)
                }
            }
            .mask {
                visible.covered.reduce(Path(CGRect(origin: .zero, size: area.size))) { path, rect in path.subtracting(Path(rect)) }
            }
        }
        .accessibilityHidden(true)
    }
}
