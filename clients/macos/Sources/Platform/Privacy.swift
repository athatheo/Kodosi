import AppKit
import ApplicationServices
import CoreGraphics
import Darwin
import KodosiDesign
import SwiftUI

enum Privacy {
    enum Pane {
        case fullDiskAccess
        case appManagement
        case accessibility
        case screenRecording
        case microphone
        case localNetwork

        fileprivate var anchor: String {
            switch self {
            case .fullDiskAccess: "Privacy_AllFiles"
            case .appManagement: "Privacy_AppBundles"
            case .accessibility: "Privacy_Accessibility"
            case .screenRecording: "Privacy_ScreenCapture"
            case .microphone: "Privacy_Microphone"
            case .localNetwork: "Privacy_LocalNetwork"
            }
        }
    }

    static var fullDiskAccess: Bool {
        let home = URL(filePath: NSHomeDirectory())
        let protected = ["Library/Safari", "Library/Containers/com.apple.Safari", "Library/Mail", "Library/Messages"]
            .map { home.appending(path: $0).path(percentEncoded: false) }
            .first { FileManager.default.fileExists(atPath: $0) }
        return protected.map { access($0, R_OK) == 0 } ?? false
    }

    static var accessibility: Bool {
        AXIsProcessTrusted()
    }

    static var screenRecording: Bool {
        CGPreflightScreenCaptureAccess()
    }

    static func ask(for pane: Pane) -> Bool {
        switch pane {
        case .accessibility:
            _ = AXIsProcessTrustedWithOptions(["AXTrustedCheckOptionPrompt": true] as CFDictionary)
            return true
        case .screenRecording:
            _ = CGRequestScreenCaptureAccess()
            return true
        case .fullDiskAccess, .appManagement, .microphone, .localNetwork:
            return false
        }
    }

    static func open(_ pane: Pane) {
        go("x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension?\(pane.anchor)")
    }

    static func openNotifications() {
        go("x-apple.systempreferences:com.apple.Notifications-Settings.extension?id=\(Bundle.main.bundleIdentifier ?? "")")
    }

    private static func go(_ address: String) {
        if let url = URL(string: address) {
            NSWorkspace.shared.open(url)
        }
    }
}

enum PrivacyApp {
    case kodosi
    case screen

    var url: URL {
        switch self {
        case .kodosi: Bundle.main.bundleURL
        case .screen: Bundle.main.bundleURL.appending(path: "Contents/Helpers/Kodosi.app")
        }
    }

    var icon: NSImage {
        switch self {
        case .kodosi: NSApp.applicationIconImage
        case .screen: NSWorkspace.shared.icon(forFile: url.path(percentEncoded: false))
        }
    }
}

final class PrivacyGuide {
    static let shared = PrivacyGuide()

    private var panel: GuidePanel?
    private var activation: any NSObjectProtocol?
    private var macOSAsks = false

    var isShowing: Bool {
        panel != nil
    }

    func show(_ pane: Privacy.Pane, for app: PrivacyApp = .kodosi, theme: AppTheme) {
        guard app == .kodosi, Privacy.ask(for: pane) else {
            return guide(pane, for: app, theme: theme)
        }
        // A question of macOS takes the focus from Kodosi, so the guide shows only when macOS asks nothing.
        macOSAsks = !NSApp.isActive
        let resigning = NotificationCenter.default.addObserver(
            forName: NSApplication.didResignActiveNotification, object: nil, queue: .main,
        ) { [weak self] _ in
            MainActor.assumeIsolated { self?.macOSAsks = true }
        }
        Task { [weak self] in
            try? await Task.sleep(for: .seconds(1))
            NotificationCenter.default.removeObserver(resigning)
            guard let self, !macOSAsks else { return }
            guide(pane, for: app, theme: theme)
        }
    }

    private func guide(_ pane: Privacy.Pane, for app: PrivacyApp, theme: AppTheme) {
        Privacy.open(pane)
        let panel = panel ?? GuidePanel()
        let card = PrivacyCard(pane: pane, app: app) { [weak self] in self?.close() }
            .environment(\.theme, theme)
            .environment(\.colorScheme, theme.isDark ? .dark : .light)
        panel.contentView = NSHostingView(rootView: card)
        let size = panel.contentView?.fittingSize ?? NSSize(width: 380, height: 86)
        if let screen = NSApp.keyWindow?.screen ?? NSScreen.main {
            let frame = screen.visibleFrame
            panel.setFrame(NSRect(x: frame.midX - size.width / 2, y: frame.minY + 28, width: size.width, height: size.height),
                           display: true)
        }
        panel.orderFrontRegardless()
        self.panel = panel
        activation = activation ?? NotificationCenter.default.addObserver(
            forName: NSApplication.didBecomeActiveNotification, object: nil, queue: .main,
        ) { [weak self] _ in
            MainActor.assumeIsolated { self?.close() }
        }
    }

    func close() {
        panel?.orderOut(nil)
        panel = nil
        if let activation {
            NotificationCenter.default.removeObserver(activation)
        }
        activation = nil
    }
}

private final class GuidePanel: NSPanel {
    init() {
        super.init(contentRect: .zero, styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: false)
        isFloatingPanel = true
        level = .floating
        hidesOnDeactivate = false
        isMovableByWindowBackground = true
        backgroundColor = .clear
        isOpaque = false
        hasShadow = false
        collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .transient]
    }

    override var canBecomeKey: Bool {
        true
    }
}

private struct PrivacyCard: View {
    @Environment(\.theme) private var theme
    let pane: Privacy.Pane
    let app: PrivacyApp
    let close: () -> Void

    private var lines: (title: String, then: String) {
        switch (app, pane) {
        case (.kodosi, .fullDiskAccess):
            (String(localized: "Drag Kodosi into the list"), String(localized: "If Kodosi quits, your sessions stop, and start again when it opens."))
        case (.kodosi, .screenRecording):
            (String(localized: "Turn on Kodosi in the list"), String(localized: "If Kodosi quits, your sessions stop, and start again when it opens."))
        default:
            (String(localized: "Turn on Kodosi in the list"), String(localized: "If it is not there, drag this icon into the list."))
        }
    }

    var body: some View {
        HStack(spacing: 14) {
            AppIconDrag(app: app).frame(width: 48, height: 48)
                .help(String(localized: "Drag Kodosi into the list"))
            VStack(alignment: .leading, spacing: 3) {
                Text(lines.title).appTextStyle(.headline).foregroundStyle(theme.colors.ink)
                Text(lines.then).appTextStyle(.footnote)
                    .foregroundStyle(theme.colors.inkMuted)
                    .fixedSize(horizontal: false, vertical: true)
            }
            .frame(width: 250, alignment: .leading)
            Button(action: close) {
                Image(icon: .close).font(.system(size: 10, weight: .bold)).foregroundStyle(theme.colors.inkMuted)
                    .frame(width: 22, height: 22).contentShape(Circle())
            }
            .buttonStyle(PressScaleStyle(scale: 0.88))
            .help(String(localized: "Close"))
            .accessibilityLabel(Text("Close"))
            .accessibilityIdentifier("privacy.guide.close")
        }
        .padding(.leading, 14).padding(.trailing, 10).padding(.vertical, 12)
        .raised(Radius.lg)
        .padding(14)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("privacy.guide")
    }
}

private struct AppIconDrag: NSViewRepresentable {
    let app: PrivacyApp

    func makeNSView(context _: Context) -> AppIconSource {
        AppIconSource(app: app)
    }

    func updateNSView(_: AppIconSource, context _: Context) {}

    final class AppIconSource: NSView, NSDraggingSource {
        private let app: PrivacyApp

        init(app: PrivacyApp) {
            self.app = app
            super.init(frame: .zero)
        }

        @available(*, unavailable)
        required init?(coder _: NSCoder) {
            nil
        }

        override var mouseDownCanMoveWindow: Bool {
            false
        }

        override func acceptsFirstMouse(for _: NSEvent?) -> Bool {
            true
        }

        override func draw(_: NSRect) {
            app.icon.draw(in: bounds)
        }

        override func mouseDown(with _: NSEvent) {}

        override func mouseDragged(with event: NSEvent) {
            let item = NSDraggingItem(pasteboardWriter: app.url as NSURL)
            item.setDraggingFrame(bounds, contents: app.icon)
            beginDraggingSession(with: [item], event: event, source: self)
        }

        func draggingSession(_: NSDraggingSession, sourceOperationMaskFor _: NSDraggingContext) -> NSDragOperation {
            .copy
        }
    }
}
