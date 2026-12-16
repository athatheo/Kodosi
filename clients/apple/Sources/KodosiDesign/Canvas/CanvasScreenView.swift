import KodosiBridge
import SwiftUI
#if os(macOS)
    import AppKit
#endif

private let control = CanvasBar.key

public enum ScreenGrant {
    case recording
    case control
}

public struct AllowScreenAction {
    private let allow: (ScreenGrant) -> Void

    public init(_ allow: @escaping (ScreenGrant) -> Void) {
        self.allow = allow
    }

    public func callAsFunction(_ grant: ScreenGrant) {
        allow(grant)
    }
}

public extension EnvironmentValues {
    @Entry var allowScreen: AllowScreenAction?
}

public struct CanvasScreenView: View {
    let session: RuntimeSession
    let feed: ScreenFeed
    var typing = false

    public init(session: RuntimeSession, feed: ScreenFeed, typing: Bool = false) {
        self.session = session
        self.feed = feed
        self.typing = typing
    }

    public var body: some View {
        if session.kind == .local {
            ThisScreen(shared: session.canvas?.screen?.shared ?? false, feed: feed)
        } else {
            VStack(spacing: 0) {
                ScreenBar(feed: feed).zIndex(1)
                if feed.access?.input == false, [.live, .resting].contains(feed.showing) {
                    UncontrolledLine(computer: session.hostLabel)
                }
                ScreenStage(computer: session.hostLabel, feed: feed, typing: typing)
                    .id(feed.shareID)
            }
        }
    }
}

private struct ThisScreen: View {
    @Environment(\.allowScreen) private var allowScreen
    let shared: Bool
    let feed: ScreenFeed
    @State private var turning = false
    @State private var problem: String?
    @State private var access: ScreenAccess?
    @State private var revision = 0

    var body: some View {
        let missing = access.flatMap(Self.missing)
        let working = turning || (shared && access == nil && problem == nil)
        SessionStateCard(symbol: .display, title: String(localized: "This Mac's screen", bundle: .module),
                         message: problem ?? message(missing), working: working)
        {
            if !shared {
                Button {
                    guard !turning else { return }
                    turning = true
                    problem = nil
                    Task {
                        do {
                            try await feed.share()
                        } catch {
                            problem = error.localizedDescription
                        }
                        turning = false
                    }
                } label: {
                    Text("Turn on", bundle: .module)
                }
                .buttonStyle(.kodosi(.secondary))
                .disabled(turning)
                .accessibilityIdentifier("canvas.screen.turnOn")
            } else if problem != nil {
                Button { revision += 1 } label: { Text("Try again", bundle: .module) }
                    .buttonStyle(.kodosi(.secondary))
                    .accessibilityIdentifier("canvas.screen.retry")
            } else if let missing, let allowScreen {
                Button { allowScreen(missing) } label: { Text("Allow…", bundle: .module) }
                    .buttonStyle(.kodosi(.secondary))
                    .accessibilityIdentifier("canvas.screen.allow")
            }
        }
        .accessibilityIdentifier("canvas.screen.here")
        .task(id: shared ? revision : nil) {
            access = nil
            problem = nil
            guard shared else { return }
            let current = await feed.accessHere()
            guard !Task.isCancelled else { return }
            if let current {
                access = current
            } else {
                problem = String(localized: "Couldn't check screen access.", bundle: .module)
            }
        }
        #if os(macOS)
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in
            if shared { revision += 1 }
        }
        #endif
    }

    private static func missing(_ access: ScreenAccess) -> ScreenGrant? {
        guard access.screen else { return .recording }
        return access.input ? nil : .control
    }

    private func message(_ missing: ScreenGrant?) -> String {
        if turning || (shared && access == nil) { return String(localized: "Checking…", bundle: .module) }
        guard shared else { return String(localized: "Sharing is off", bundle: .module) }
        return switch missing {
        case .recording: String(localized: "macOS does not let Kodosi record this screen yet.", bundle: .module)
        case .control: String(localized: "Your other devices show it on this canvas, without control.", bundle: .module)
        case nil: String(localized: "Your other devices show it on this canvas.", bundle: .module)
        }
    }
}

struct ScreenStage: View {
    @Environment(\.appearsActive) private var appearsActive
    @Environment(\.theme) private var theme
    @Environment(\.displayScale) private var displayScale
    @Environment(\.onScreen) private var onScreen
    let computer: String
    let feed: ScreenFeed
    let typing: Bool
    var controlled: DesktopTools?
    @State private var inside = false
    @State private var tries = 0
    @State private var copies = 0

    private struct Watch: Equatable {
        let onScreen: Bool
        let tries: Int
    }

    var body: some View {
        let showing = feed.showing
        let pictured = showing == .live || showing == .resting
        GeometryReader { area in
            let placement = feed.placement(in: area.size)
            ZStack {
                theme.colors.terminal
                if feed.shared {
                    VideoView(feed: feed, placement: placement, resting: showing == .resting)
                        .opacity(pictured ? 1 : 0)
                }
                if feed.canControl {
                    ScreenInputArea(feed: feed, typing: typing, inside: $inside)
                        .onDisappear { inside = false }
                } else if feed.window, pictured {
                    WindowZoom(feed: feed, size: area.size)
                }
                if pictured, let controlled, let placement {
                    WindowPointer(tools: controlled, placement: placement, size: area.size, showArrow: !(inside && appearsActive))
                } else if pictured, !feed.window {
                    ScreenPointer(feed: feed, placement: placement, size: area.size)
                        .opacity(inside && appearsActive ? 0 : 1)
                }
                VideoCover(showing: showing, computer: computer, failed: String(localized: "Can't show the screen", bundle: .module),
                           failure: feed.failure, identifier: "canvas.screen") { tries += 1 }
                CopiedNotice(copies: copies)
            }
        }
        .animation(theme.motion.fade, value: showing)
        .clipped()
        .onGeometryChange(for: CGSize.self) { $0.size } action: { feed.viewSize = $0 }
        .onChange(of: displayScale, initial: true) { _, scale in feed.viewScale = scale }
        .onChange(of: feed.offline) { _, offline in
            if !offline, feed.failure != nil {
                tries += 1
            }
        }
        .task(id: Watch(onScreen: onScreen, tries: tries)) {
            if onScreen, feed.shared {
                await feed.watch { words in
                    Pasteboard.copy(words)
                    copies += 1
                }
            }
        }
    }
}

private struct WindowPointer: View {
    let tools: DesktopTools
    let placement: VideoPlacement
    let size: CGSize
    let showArrow: Bool

    var body: some View {
        let feed = tools.control.feed
        let phase = tools.control.state?.phase
        if phase == .agent || phase == .live, let marker = feed.windowMark {
            DesktopPointer(session: tools.session, marker: marker,
                           frame: placement.viewRect(marker.frame(in: placement.source), in: size), directed: phase == .live)
        }
        let pointer = phase == .human ? feed.pointer.map { CGPoint(x: $0.x, y: $0.y) } : nil
        if let point = phase == .human || feed.trackpad ? feed.aiming ?? pointer : nil {
            let at = placement.viewPoint(point, in: size)
            CanvasPointer(target: CGRect(origin: at, size: .zero), viewport: size,
                          clicks: feed.windowClicks, showArrow: showArrow) { EmptyView() }
        }
    }
}

private struct ScreenPointer: View {
    private static let smallest: CGFloat = 0.6

    let feed: ScreenFeed
    let placement: VideoPlacement?
    let size: CGSize

    var body: some View {
        if let placement, let pointer = feed.pointer, let shape = feed.shapes[pointer.shape], shape.size.width > 0 {
            let scale = max(placement.fit(in: size), Self.smallest)
            let at = placement.viewPoint(feed.aiming ?? CGPoint(x: pointer.x, y: pointer.y), in: size)
            Image(decorative: shape.image, scale: CGFloat(shape.image.width) / shape.size.width)
                .resizable()
                .frame(width: shape.size.width * scale, height: shape.size.height * scale)
                .position(x: at.x + (shape.size.width / 2 - shape.hotspot.x) * scale,
                          y: at.y + (shape.size.height / 2 - shape.hotspot.y) * scale)
                .allowsHitTesting(false)
                .accessibilityHidden(true)
        }
    }
}

private struct UncontrolledLine: View {
    @Environment(\.theme) private var theme
    let computer: String

    var body: some View {
        Text("\(computer) does not allow control. Allow it in Kodosi's settings there.", bundle: .module)
            .appTextStyle(.footnote).fontWeight(.medium).foregroundStyle(theme.colors.caution)
            .fixedSize(horizontal: false, vertical: true)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, 12).padding(.bottom, 6)
            .accessibilityIdentifier("canvas.screen.uncontrolled")
    }
}

private struct ScreenBar: View {
    @Environment(\.theme) private var theme
    let feed: ScreenFeed
    @State private var picking = false

    var body: some View {
        HStack(spacing: 4) {
            sources
            if feed.zoom > 1 {
                IconButton(title: "Show the whole screen", bundle: .module, symbol: .shrink,
                           identifier: "canvas.screen.whole", size: control)
                {
                    feed.showWhole()
                }
                .transition(.opacity)
            }
            Spacer(minLength: 0)
            #if os(iOS)
                if feed.access?.input != false {
                    @Bindable var screen = feed
                    Toggle(isOn: $screen.trackpad) { Text("Trackpad", bundle: .module) }
                        .toggleStyle(.button)
                        .font(.subheadline)
                        .accessibilityIdentifier("canvas.screen.trackpad")
                        .accessibilityHint(Text("Slide to move, tap to click, hold to drag. Scroll with two fingers.", bundle: .module))
                }
            #endif
        }
        .padding(.horizontal, 6).frame(height: control + 8)
        .animation(theme.motion.snappy, value: feed.zoom > 1)
    }

    private var sourceFace: some View {
        HStack(spacing: 6) {
            Image(icon: Self.symbol(of: feed.source)).font(scaled: 11, weight: .semibold).foregroundStyle(theme.colors.inkMuted)
            Text(name(of: feed.source)).lineLimit(1).truncationMode(.middle).foregroundStyle(theme.colors.ink)
            Image(icon: .chevronDown).font(scaled: 8.5, weight: .bold).foregroundStyle(theme.colors.inkFaint)
        }
        .appTextStyle(.footnote).fontWeight(.medium)
        .padding(.horizontal, 10).frame(height: control - 2).frame(maxWidth: 280)
        .wellCapsule()
        .contentShape(Capsule())
    }

    private var sources: some View {
        #if os(macOS)
            Button { picking.toggle() } label: { sourceFace }
                .buttonStyle(PressScaleStyle())
                .help(String(localized: "Show another display or window", bundle: .module))
                .accessibilityLabel(Text(name(of: feed.source)))
                .accessibilityHint(Text("Show another display or window", bundle: .module))
                .accessibilityIdentifier("canvas.screen.source")
                .kodosiPopover(isPresented: $picking, arrowEdge: .bottom, alignment: .leading) {
                    SteadyScrollView {
                        VStack(alignment: .leading, spacing: 1) {
                            ForEach(choices, id: \.source) { choice in
                                Button {
                                    picking = false
                                    feed.show(choice.source)
                                } label: {
                                    MenuRow(title: choice.title, symbol: Self.symbol(of: choice.source), detail: choice.detail,
                                            selected: choice.source == feed.source)
                                }
                                .buttonStyle(.plain)
                                .accessibilityIdentifier("canvas.screen.source.\(choice.identifier)")
                            }
                        }
                        .padding(6)
                    }
                    .frame(width: 320).frame(maxHeight: 380).fixedSize(horizontal: false, vertical: true)
                }
        #else
            Menu {
                ForEach(choices, id: \.source) { choice in
                    Button { feed.show(choice.source) } label: {
                        Label { Text(choice.detail.map { "\(choice.title) – \($0)" } ?? choice.title) } icon: {
                            Image(icon: choice.source == feed.source ? .check : Self.symbol(of: choice.source))
                        }
                    }
                }
            } label: {
                sourceFace
            }
            .accessibilityLabel(Text(name(of: feed.source)))
            .accessibilityHint(Text("Show another display or window", bundle: .module))
            .accessibilityIdentifier("canvas.screen.source")
        #endif
    }

    private struct Choice {
        let source: ScreenSource
        let title: String
        let detail: String?
        let identifier: String
    }

    private var choices: [Choice] {
        let displays = feed.sources.displays.map { display in
            Choice(source: .display(display.id), title: displayName(display.id),
                   detail: "\(Int(display.width.rounded())) × \(Int(display.height.rounded()))", identifier: "display.\(display.id)")
        }
        let windows = feed.sources.windows.map { window in
            Choice(source: .window(window.id), title: window.title.isEmpty ? window.app : window.title,
                   detail: window.title.isEmpty ? nil : window.app, identifier: "window.\(window.id)")
        }
        return displays + windows
    }

    private func name(of source: ScreenSource?) -> String {
        switch source {
        case let .display(id):
            displayName(id)
        case let .window(id):
            feed.sources.windows.first { $0.id == id }.map { $0.title.isEmpty ? $0.app : $0.title }
                ?? String(localized: "Window", bundle: .module)
        case nil:
            String(localized: "Screen", bundle: .module)
        }
    }

    private func displayName(_ id: UInt32) -> String {
        let number = (feed.sources.displays.firstIndex { $0.id == id } ?? 0) + 1
        return number == 1 ? String(localized: "Main display", bundle: .module) : String(localized: "Display \(number)", bundle: .module)
    }

    private static func symbol(of source: ScreenSource?) -> KodosiIcon {
        if case .window = source {
            return .window
        }
        return .display
    }
}
