import KodosiBridge
import SwiftUI

public struct DesktopTools: Sendable {
    let session: RuntimeSession
    let control: DesktopControl

    @MainActor
    public init(_ session: RuntimeSession, store: CanvasStore) {
        self.session = session
        control = store.desktop(session)
    }
}

private struct DesktopMark: View {
    let session: RuntimeSession

    var body: some View {
        if session.isDosi {
            DosiFace(mood: .resting, size: 18, still: true)
        } else {
            AgentMark(session: session, size: 18)
        }
    }
}

public struct DesktopStrip: View {
    @Environment(\.theme) private var theme
    private let tools: DesktopTools
    public init(_ tools: DesktopTools) { self.tools = tools }

    public var body: some View {
        let control = tools.control
        VStack(spacing: 0) {
            if let state = control.state, state.run != nil, !control.watching, control.takeover == nil {
                DesktopActions(tools: tools, state: state).padding(.horizontal, 8).padding(.vertical, 4)
                    .raised(Radius.sm, fill: theme.colors.raised)
            }
            if let failure = control.failure, !control.watching, control.state?.run != nil {
                Text(verbatim: failure).appTextStyle(.footnote).foregroundStyle(theme.colors.caution)
            }
        }
        .frame(maxWidth: .infinity)
    }
}

public struct DesktopPill: View {
    @Environment(\.theme) private var theme
    private let tools: DesktopTools
    public init(_ tools: DesktopTools) { self.tools = tools }

    public var body: some View {
        if let takeover = tools.control.takeover, tools.control.here {
            TakeoverBar(live: takeover, window: tools.control.state?.window)
        } else if let state = tools.control.state, tools.control.here {
            DesktopActions(tools: tools, state: state, compact: true)
                .padding(.leading, 10).padding(.trailing, 5).padding(.vertical, 4)
                .raised(Radius.lg, fill: theme.colors.raised)
        }
    }
}

private struct DesktopActions: View {
    @Environment(\.theme) private var theme
    let tools: DesktopTools
    let state: DesktopState
    var expanded = false
    var compact = false
    private var control: DesktopControl { tools.control }
    private var prefix: String { compact ? "desktop.pill" : "desktop" }
    private var presented: Bool { control.here || expanded }

    var body: some View {
        HStack(spacing: 8) {
            if state.phase == .human || state.phase == .live {
                Image(icon: .person).font(scaled: 17).foregroundStyle(theme.colors.inkMuted).accessibilityHidden(true)
            } else {
                DesktopMark(session: tools.session)
            }
            VStack(alignment: .leading, spacing: 1) {
                if !compact {
                    Text(verbatim: [state.computer?.name, state.window ?? tools.session.name].compactMap(\.self).joined(separator: " · "))
                        .appTextStyle(.subhead).truncationMode(.middle)
                }
                caption.appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted).lineLimit(2)
            }
            .lineLimit(1).frame(maxWidth: .infinity, alignment: .leading)
            if !presented, state.watchable, [.agent, .human, .paused, .live].contains(state.phase) {
                Button(action: control.watch) { Text("Watch", bundle: .module) }
                    .buttonStyle(.kodosi(.secondary, size: .small)).accessibilityIdentifier("desktop.watch")
            } else if expanded {
                TakeoverKey(tools)
            }
            if state.canResume {
                Button(action: control.resume) { Text("Resume", bundle: .module) }
                    .buttonStyle(.kodosi(.primary, size: .small)).disabled(control.changing)
                    .accessibilityIdentifier("\(prefix).resume")
            }
            StopKey(size: 28, tint: theme.colors.danger, label: Text("Stop control", bundle: .module), action: control.stop)
                .accessibilityIdentifier("\(prefix).stop").tip(Text("Stop control", bundle: .module))
        }
        .foregroundStyle(theme.colors.ink)
    }

    private var caption: Text {
        switch state.phase {
        case .human, .live:
            if state.mine { return Text("You", bundle: .module) }
            if let driver = state.driver { return Text(verbatim: driver) }
            return Text("Another device", bundle: .module)
        case .paused:
            if state.result == "obstructed" { return Text("Something covers the window. Try again.", bundle: .module) }
            return Text("Paused", bundle: .module)
        case .agent:
            switch state.result {
            case "verified": return Text("Verified", bundle: .module)
            case "sent": return Text("Input sent", bundle: .module)
            case "observed": return Text("Window read", bundle: .module)
            case "not_observed", "outcome_unknown", "stale_view": return Text("Not confirmed", bundle: .module)
            default: break
            }
            switch state.activity {
            case .point: return Text("Pointing", bundle: .module)
            case .click: return Text("Clicking", bundle: .module)
            case .type: return Text("Typing", bundle: .module)
            case .scroll: return Text("Scrolling", bundle: .module)
            case .drag: return Text("Dragging", bundle: .module)
            default: return Text(verbatim: tools.session.isDosi ? "Dosi" : tools.session.agent.label)
            }
        default: return Text("Checking…", bundle: .module)
        }
    }
}

public struct DesktopWatch: View {
    @Environment(\.theme) private var theme
    private let tools: DesktopTools
    private let close: () -> Void
    @State private var typing = false

    public init(_ tools: DesktopTools, close: @escaping () -> Void) {
        self.tools = tools
        self.close = close
    }

    public var body: some View {
        let control = tools.control
        @Bindable var feed = control.feed
        VStack(spacing: 0) {
            if let state = control.state {
                if let live = control.takeover {
                    TakeoverBar(live: live, window: state.window).padding(6)
                } else {
                    DesktopActions(tools: tools, state: state, expanded: true).padding(8)
                }
                if let failure = control.failure {
                    Text(verbatim: failure).appTextStyle(.footnote).foregroundStyle(theme.colors.caution)
                }
                ScreenStage(computer: state.computer?.name ?? tools.session.hostLabel, feed: control.feed, typing: typing, controlled: tools)
                    .id(control.feed.shareID)
                HStack(spacing: 8) {
                    Button { control.hide(); close() } label: { Text("Close", bundle: .module) }
                        .buttonStyle(.kodosi(.ghost, size: .small)).accessibilityIdentifier("desktop.hide")
                    if !state.watching.isEmpty {
                        Menu {
                            ForEach(Array(state.watching.enumerated()), id: \.offset) { _, name in
                                Text(verbatim: name)
                            }
                        } label: {
                            HStack(spacing: 4) {
                                Image(icon: .eye)
                                Text(verbatim: String(state.watching.count))
                            }.appTextStyle(.footnote)
                        }
                        .menuIndicator(.hidden)
                        .accessibilityLabel(Text(verbatim: state.watching.joined(separator: ", ")))
                        .accessibilityIdentifier("desktop.viewers")
                    }
                    Spacer()
                    if state.phase == .agent {
                        Button { feed.followAgent(!feed.followsAgent) } label: { Text("Follow agent", bundle: .module) }
                            .buttonStyle(.kodosi(feed.followsAgent ? .primary : .secondary, size: .small))
                            .accessibilityAddTraits(feed.followsAgent ? .isSelected : [])
                            .disabled(feed.showing != .live)
                            .accessibilityIdentifier("desktop.follow")
                    }
                    if feed.zoom > 1 {
                        IconButton(title: "Show the whole screen", bundle: .module, symbol: .shrink, identifier: "desktop.whole",
                                   action: feed.showWhole)
                    }
                    #if os(iOS)
                        if feed.canControl {
                            Toggle(isOn: $feed.trackpad) { Text("Trackpad", bundle: .module) }
                                .toggleStyle(.button).font(.subheadline).accessibilityIdentifier("desktop.trackpad")
                                .accessibilityHint(Text("Slide to move, tap to click, hold to drag. Scroll with two fingers.", bundle: .module))
                            IconButton(title: "Keyboard", bundle: .module, symbol: typing ? .hideKeyboard : .keyboard,
                                       identifier: "desktop.keyboard", active: typing) { typing.toggle() }
                        }
                    #endif
                }
                .padding(8)
            }
        }
        .onChange(of: feed.canControl) { _, active in if !active { typing = false } }
    }
}

struct WindowZoom: View {
    let feed: ScreenFeed
    let size: CGSize
    @State private var previous: CGFloat = 1
    @State private var distance = CGSize.zero

    var body: some View {
        Color.clear.contentShape(Rectangle())
            .gesture(MagnifyGesture().onChanged { value in
                let anchor = CGPoint(x: size.width * value.startAnchor.x, y: size.height * value.startAnchor.y)
                feed.zoom(by: value.magnification / previous, at: anchor, in: size)
                previous = value.magnification
            }.onEnded { _ in previous = 1 })
            .simultaneousGesture(DragGesture().onChanged { value in
                feed.pan(by: CGSize(width: value.translation.width - distance.width, height: value.translation.height - distance.height), in: size)
                distance = value.translation
            }.onEnded { _ in distance = .zero })
    }
}

public struct DesktopPointer: View {
    @Environment(\.theme) private var theme
    let session: RuntimeSession
    let marker: DesktopState.Marker
    let frame: CGRect
    let directed: Bool
    @State private var visible = true

    public init(session: RuntimeSession, marker: DesktopState.Marker, frame: CGRect, directed: Bool) {
        self.session = session
        self.marker = marker
        self.frame = frame
        self.directed = directed
    }

    public var body: some View {
        let pointing = marker.action == "point"
        let click = marker.action == "click" || marker.action == "set"
        GeometryReader { area in
            CanvasPointer(target: frame, viewport: area.size, pointing: pointing, clicks: click ? marker.step : 0,
                          verified: marker.verified)
            {
                if !directed {
                    HStack(spacing: 5) {
                        DesktopMark(session: session)
                        if let note = marker.note {
                            Text(verbatim: note).appTextStyle(.footnote).foregroundStyle(theme.colors.ink)
                                .lineLimit(3).fixedSize(horizontal: false, vertical: true)
                                .frame(maxWidth: min(172, max(0, area.size.width - 70)), alignment: .leading)
                        } else if marker.verified {
                            Image(icon: .check).font(scaled: 11, weight: .bold).foregroundStyle(theme.colors.ready)
                        }
                    }
                    .fixedSize()
                    .padding(3).padding(.trailing, marker.verified || marker.note != nil ? 5 : 0)
                    .background {
                        if marker.note != nil || marker.verified {
                            BezelBackground(shape: RoundedRectangle(cornerRadius: Radius.sm, style: .continuous),
                                            fill: theme.colors.lifted, bezel: .quiet)
                        }
                    }
                }
            }
            .animation(theme.motion.snappy, value: marker.step)
        }
        .opacity(visible ? 1 : 0)
        .animation(visible ? nil : theme.motion.fade, value: visible)
        .task(id: marker.step) {
            visible = true
            if !pointing {
                try? await Task.sleep(for: .seconds(1.6))
                if !Task.isCancelled { visible = false }
            }
        }
        .accessibilityHidden(true).allowsHitTesting(false)
    }
}
