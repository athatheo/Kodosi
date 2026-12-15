import AppKit
import ApplicationServices
import CoreGraphics
import KodosiDesign
import KodosiLinks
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

    private struct HelperAccess: Decodable {
        let screen: Bool
    }

    static var accessibility: Bool {
        AXIsProcessTrusted()
    }

    /// Reads Screen Recording from a fresh helper child so "Later" updates match without relaunch.
    static func freshScreenRecording() async -> Bool {
        let helper = Bundle.main.bundleURL.appending(path: "Contents/Helpers/kodosi-screen")
        guard FileManager.default.isExecutableFile(atPath: helper.path(percentEncoded: false)) else {
            return CGPreflightScreenCaptureAccess()
        }
        let data: Data? = await withCheckedContinuation { continuation in
            DispatchQueue.global(qos: .userInitiated).async {
                let process = Process()
                let pipe = Pipe()
                process.executableURL = helper
                process.arguments = ["--access"]
                process.standardOutput = pipe
                process.standardError = FileHandle.nullDevice
                do {
                    try process.run()
                    let output = pipe.fileHandleForReading.readDataToEndOfFile()
                    process.waitUntilExit()
                    continuation.resume(returning: process.terminationStatus == 0 ? output : nil)
                } catch {
                    continuation.resume(returning: nil)
                }
            }
        }
        guard let data, let decoded = try? JSONDecoder().decode(HelperAccess.self, from: data) else {
            return CGPreflightScreenCaptureAccess()
        }
        return decoded.screen
    }

    static func open(_ pane: Pane) {
        go("x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension?\(pane.anchor)")
    }

    static func openNotifications() {
        go("x-apple.systempreferences:com.apple.Notifications-Settings.extension?id=\(Bundle.main.bundleIdentifier ?? "")")
    }

    private static func go(_ address: String) {
        if let url = URL(string: address) {
            ExternalOpen.open(url)
        }
    }
}

final class PrivacyGuide {
    static let shared = PrivacyGuide()
    private static let systemSettingsBundleID = "com.apple.systempreferences"

    private var panel: GuidePanel?
    private var pane: Privacy.Pane?
    private var dropped = false
    private var activation: any NSObjectProtocol?
    private var workspaceActivation: any NSObjectProtocol?

    var isActive: Bool {
        guard panel != nil else { return false }
        guard !dropped else {
            return NSWorkspace.shared.frontmostApplication?.bundleIdentifier == Self.systemSettingsBundleID
        }
        return true
    }

    func show(_ pane: Privacy.Pane, theme: AppTheme) {
        if panel != nil, self.pane == pane, !dropped {
            return
        }
        let panel = panel ?? GuidePanel()
        self.panel = panel
        self.pane = pane
        dropped = false
        let card = PrivacyCard(pane: pane, close: { [weak self] in self?.close() }, onDrop: { [weak self] in
            self?.acceptedDrop()
        })
        .environment(\.theme, theme)
        .environment(\.colorScheme, theme.isDark ? .dark : .light)
        panel.contentView = NSHostingView(rootView: card)
        let size = panel.contentView?.fittingSize ?? NSSize(width: 380, height: 86)
        if let screen = NSApp.keyWindow?.screen ?? NSScreen.main {
            let frame = screen.visibleFrame
            panel.setFrame(NSRect(x: frame.midX - size.width / 2, y: frame.minY + 28, width: size.width, height: size.height),
                           display: true)
        }
        if activation == nil {
            activation = NotificationCenter.default.addObserver(
                forName: NSApplication.didBecomeActiveNotification, object: nil, queue: .main,
            ) { [weak self] _ in
                MainActor.assumeIsolated { self?.close() }
            }
        }
        if workspaceActivation == nil {
            workspaceActivation = NSWorkspace.shared.notificationCenter.addObserver(
                forName: NSWorkspace.didActivateApplicationNotification, object: nil, queue: .main,
            ) { [weak self] notification in
                let app = notification.userInfo?[NSWorkspace.applicationUserInfoKey] as? NSRunningApplication
                let bundleID = app?.bundleIdentifier
                MainActor.assumeIsolated {
                    guard let self, self.dropped, bundleID != Self.systemSettingsBundleID else { return }
                    self.close()
                }
            }
        }
        Privacy.open(pane)
        panel.orderFrontRegardless()
    }

    private func acceptedDrop() {
        switch pane {
        case .fullDiskAccess, .screenRecording:
            // Keep the handoff active while System Settings stays frontmost for macOS's relaunch prompt,
            // without covering its authentication sheet.
            dropped = true
            panel?.orderOut(nil)
        default:
            close()
        }
    }

    func close() {
        panel?.orderOut(nil)
        panel = nil
        pane = nil
        dropped = false
        if let activation {
            NotificationCenter.default.removeObserver(activation)
        }
        activation = nil
        if let workspaceActivation {
            NSWorkspace.shared.notificationCenter.removeObserver(workspaceActivation)
        }
        workspaceActivation = nil
    }
}

private final class GuidePanel: NSPanel {
    init() {
        super.init(contentRect: .zero, styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: false)
        isFloatingPanel = true
        becomesKeyOnlyIfNeeded = true
        allowsToolTipsWhenApplicationIsInactive = true
        level = .floating
        hidesOnDeactivate = false
        isMovableByWindowBackground = true
        backgroundColor = .clear
        isOpaque = false
        hasShadow = false
        collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .transient]
    }

    override var canBecomeKey: Bool {
        false
    }

    override var canBecomeMain: Bool {
        false
    }
}

private struct PrivacyCard: View {
    @Environment(\.theme) private var theme
    let pane: Privacy.Pane
    let close: () -> Void
    let onDrop: () -> Void

    private var hint: String {
        switch pane {
        case .fullDiskAccess: String(localized: "If Kodosi quits, your sessions stop, and start again when it opens.")
        case .screenRecording: String(localized: "If macOS offers to quit Kodosi, choose Later.")
        default: String(localized: "Turn on Kodosi in the list")
        }
    }

    var body: some View {
        HStack(spacing: 10) {
            AppIconDrag(onDrop: onDrop).frame(width: 42, height: 42)
                .accessibilityLabel(Text("Drag Kodosi into the list"))
                .help(String(localized: "Turn on Kodosi in the list"))
            Text("Drag Kodosi into the list")
                .appTextStyle(.subhead).foregroundStyle(theme.colors.ink)
                .fixedSize()
                .help(hint)
                .accessibilityHint(hint)
            Button(action: close) {
                Image(icon: .close).font(.system(size: 10, weight: .bold)).foregroundStyle(theme.colors.inkMuted)
                    .frame(width: 22, height: 22).contentShape(Circle())
            }
            .buttonStyle(PressScaleStyle(scale: 0.88))
            .help(String(localized: "Close"))
            .accessibilityLabel(Text("Close"))
            .accessibilityIdentifier("privacy.guide.close")
        }
        .padding(8)
        .raised(Radius.lg)
        .padding(14)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("privacy.guide")
    }
}

private struct AppIconDrag: NSViewRepresentable {
    let onDrop: () -> Void

    func makeNSView(context _: Context) -> AppIconSource {
        let view = AppIconSource()
        view.onDrop = onDrop
        return view
    }

    func updateNSView(_ view: AppIconSource, context _: Context) {
        view.onDrop = onDrop
    }

    final class AppIconSource: NSView, NSDraggingSource {
        var onDrop: (() -> Void)?

        override var mouseDownCanMoveWindow: Bool {
            false
        }

        override func acceptsFirstMouse(for _: NSEvent?) -> Bool {
            true
        }

        override func draw(_: NSRect) {
            NSApp.applicationIconImage.draw(in: bounds)
        }

        override func mouseDown(with _: NSEvent) {}

        override func mouseDragged(with event: NSEvent) {
            let item = NSDraggingItem(pasteboardWriter: Bundle.main.bundleURL as NSURL)
            item.setDraggingFrame(bounds, contents: NSApp.applicationIconImage)
            beginDraggingSession(with: [item], event: event, source: self)
        }

        func draggingSession(_: NSDraggingSession, sourceOperationMaskFor _: NSDraggingContext) -> NSDragOperation {
            .copy
        }

        func draggingSession(_: NSDraggingSession, endedAt _: NSPoint, operation: NSDragOperation) {
            if !operation.isEmpty {
                onDrop?()
            }
        }
    }
}
