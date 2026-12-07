import AppKit
import ApplicationServices
import CoreGraphics
import Darwin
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

    static var fullDiskAccess: Bool {
        let home = URL(filePath: NSHomeDirectory())
        let protected = ["Library/Safari", "Library/Containers/com.apple.Safari", "Library/Mail", "Library/Messages"]
            .map { home.appending(path: $0).path(percentEncoded: false) }
            .first { FileManager.default.fileExists(atPath: $0) }
        return protected.map { access($0, R_OK) == 0 } ?? false
    }

    private struct HelperAccess: Decodable {
        let screen: Bool
    }

    static var accessibility: Bool {
        AXIsProcessTrusted()
    }

    static var screenRecording: Bool {
        CGPreflightScreenCaptureAccess()
    }

    /// Reads Screen Recording from a fresh helper child so "Later" updates match without relaunch.
    static func freshScreenRecording() async -> Bool {
        let helper = Bundle.main.bundleURL.appending(path: "Contents/Helpers/kodosi-screen")
        let fallback = screenRecording
        guard FileManager.default.isExecutableFile(atPath: helper.path(percentEncoded: false)) else {
            return fallback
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
            return fallback
        }
        return decoded.screen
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
            ExternalOpen.open(url)
        }
    }
}

final class PrivacyGuide {
    static let shared = PrivacyGuide()

    private var panel: GuidePanel?
    private var activation: any NSObjectProtocol?
    private var pendingGuide: Task<Void, Never>?

    var isShowing: Bool {
        panel != nil
    }

    func show(_ pane: Privacy.Pane, theme: AppTheme) {
        pendingGuide?.cancel()
        pendingGuide = nil
        guard Privacy.ask(for: pane) else {
            return guide(pane, theme: theme)
        }
        // A question of macOS takes the focus from Kodosi, so the guide shows only when macOS asks nothing.
        var asked = !NSApp.isActive
        let resigning = NotificationCenter.default.addObserver(
            forName: NSApplication.didResignActiveNotification, object: nil, queue: .main,
        ) { _ in
            MainActor.assumeIsolated { asked = true }
        }
        pendingGuide = Task { [weak self] in
            defer { NotificationCenter.default.removeObserver(resigning) }
            try? await Task.sleep(for: .milliseconds(400))
            guard !Task.isCancelled, let self, !asked else { return }
            pendingGuide = nil
            guide(pane, theme: theme)
        }
    }

    private func guide(_ pane: Privacy.Pane, theme: AppTheme) {
        Privacy.open(pane)
        let panel = panel ?? GuidePanel()
        let card = PrivacyCard(pane: pane) { [weak self] in self?.close() }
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
    let close: () -> Void

    private var lines: (title: String, then: String) {
        switch pane {
        case .fullDiskAccess:
            (String(localized: "Drag Kodosi into the list"), String(localized: "If Kodosi quits, your sessions stop, and start again when it opens."))
        case .screenRecording:
            (String(localized: "Turn on Kodosi in the list"), String(localized: "If macOS offers to quit Kodosi, choose Later."))
        default:
            (String(localized: "Turn on Kodosi in the list"), String(localized: "If it is not there, drag this icon into the list."))
        }
    }

    var body: some View {
        HStack(spacing: 14) {
            AppIconDrag().frame(width: 48, height: 48)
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
    func makeNSView(context _: Context) -> AppIconSource {
        AppIconSource()
    }

    func updateNSView(_: AppIconSource, context _: Context) {}

    final class AppIconSource: NSView, NSDraggingSource {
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
    }
}
