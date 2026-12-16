import AppKit
import KodosiBridge
import KodosiDesign
import KodosiLinks
import SwiftUI

public enum DesktopApp {
    public static var makeUpdateDriver: @MainActor () -> any AppUpdateDriver = { NoopUpdateDriver() }
    public static var makeListenDriver: @MainActor () -> any CallListenDriver = { NoopListenDriver() }

    public static func main() {
        KodosiDesktopApp.main()
    }
}

struct KodosiDesktopApp: App {
    @NSApplicationDelegateAdaptor private var appDelegate: AppDelegate

    var body: some Scene {
        Window("Kodosi", id: AppWindow.main.rawValue) {
            RootView()
                .frame(minWidth: AppDelegate.minimumWindowSize.width, minHeight: AppDelegate.minimumWindowSize.height)
                .environment(appDelegate.dependencies)
                .environment(appDelegate.dependencies.notes)
                .environment(\.openURL, OpenURLAction { url in
                    ExternalOpen.openIfIsolated(url) ? .handled : .systemAction
                })
                .kodosiTheme()
                .defaultAppStorage(appDelegate.storageBootstrap.defaults)
        }
        .windowStyle(.hiddenTitleBar)
        .windowResizability(.contentMinSize)
        .defaultSize(width: 1280, height: 820)
        .defaultLaunchBehavior(.presented)
        .commands { KodosiCommands(dependencies: appDelegate.dependencies) }
        Window("Notes", id: AppWindow.notes.rawValue) {
            NotesWindowView()
                .environment(\.appWindow, .notes)
                .environment(appDelegate.dependencies)
                .environment(\.openURL, OpenURLAction { url in
                    ExternalOpen.openIfIsolated(url) ? .handled : .systemAction
                })
                .kodosiTheme(ground: false)
                .defaultAppStorage(appDelegate.storageBootstrap.defaults)
        }
        .windowStyle(.hiddenTitleBar)
        .windowResizability(.contentMinSize)
        .defaultSize(width: 880, height: 680)
        .defaultLaunchBehavior(.suppressed)
        // The menu's own Notes item opens this window, and only while a notebook is open.
        .commandsRemoved()
        MenuBarExtra(isInserted: .constant(appDelegate.dependencies.settings.keepRunning
                || appDelegate.dependencies.listener.busy || appDelegate.dependencies.controlledSession != nil))
        {
            MenuBarMenu(dependencies: appDelegate.dependencies)
        } label: {
            if appDelegate.dependencies.listener.busy {
                Image(icon: .listen).accessibilityLabel(Text("Record meeting"))
            } else {
                MenuBarMarkView()
            }
        }
    }
}

private struct MenuBarMarkView: View {
    var body: some View {
        Image("MenuBarMarkTemplate")
            .renderingMode(.template)
            .accessibilityLabel(Text("Kodosi"))
    }
}

extension AppDependencies {
    var controlledSession: RuntimeSession? {
        let active = { (session: RuntimeSession) in session.kind == .local && session.hasDesktopRun }
        return sessions.first(where: active) ?? dosi.canvases.first(where: active)
    }
}

private struct MenuBarMenu: View {
    let dependencies: AppDependencies

    var body: some View {
        Button("Open Kodosi") { dependencies.showWindow() }
        if dependencies.listener.busy {
            Button("Stop listening") { dependencies.listener.stop() }
                .disabled(dependencies.listener.phase == .stopping)
        }
        if let session = dependencies.controlledSession {
            let control = dependencies.canvas.desktop(session)
            Divider()
            Text(verbatim: session.name)
            if let computer = control.state?.computer {
                Text(verbatim: computer.name)
            }
            if control.state?.canResume == true, control.state?.phase != .live {
                Button("Resume") { control.resume() }.disabled(control.changing)
            }
            Button("Stop control") { control.stop() }
        }
        if dependencies.notes.notebook != nil {
            Button("Notes") { dependencies.openNotes() }
        }
        Divider()
        Button("Quit Kodosi") { NSApp.terminate(nil) }
    }
}

struct RootView: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    @Environment(\.openWindow) private var openWindow
    @Environment(\.dismissWindow) private var dismissWindow

    var body: some View {
        Group {
            switch deps.appState {
            case .launching:
                VStack(spacing: 18) {
                    KodosiWordmark(size: 30)
                    Text("Starting").appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted).shimmer()
                }
                .accessibilityElement(children: .ignore).accessibilityLabel(Text("Starting Kodosi…"))
            case .ready:
                AppShell()
            case let .error(message):
                EmptyState(title: "Kodosi could not start") {
                    KodosiWordmark(size: 24)
                } actions: {
                    VStack(spacing: 16) {
                        Text(message).appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
                            .multilineTextAlignment(.center).frame(maxWidth: 460).textSelection(.enabled)
                        Button("Start again") { deps.retryStartup() }
                            .buttonStyle(.kodosi(.primary, size: .large))
                            .accessibilityIdentifier("root.error.retry")
                    }
                }
            case let .hostOutdated(failure):
                EmptyState(title: "Kodosi was updated") {
                    KodosiWordmark(size: 24)
                } actions: {
                    VStack(spacing: 16) {
                        Text(Self.describe(failure)).appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
                            .multilineTextAlignment(.center).frame(maxWidth: 460)
                        if let notice = deps.errorMessage {
                            ErrorNote(message: notice).frame(maxWidth: 460)
                        }
                        HStack(spacing: 8) {
                            Button("Try again") { deps.retryStartup() }
                                .buttonStyle(.kodosi(.secondary, size: .large))
                                .accessibilityIdentifier("root.hostOutdated.retry")
                            if failure.hostKind != .foreground {
                                Button(failure.hostTerminals == 0
                                    ? String(localized: "Restart Kodosi")
                                    : String(localized: "Restart it and end its sessions")) { deps.restartOutdatedHost() }
                                    .buttonStyle(.kodosi(.primary, size: .large))
                                    .accessibilityIdentifier("root.hostOutdated.restart")
                            }
                        }
                    }
                }
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background { GroundBackdrop() }
        .titleBarDrag()
        .onAppear {
            deps.openMainWindow = { [openWindow] in openWindow(id: AppWindow.main.rawValue) }
            deps.showNotesWindow = { [openWindow] in
                openWindow(id: AppWindow.notes.rawValue)
                AppWindow.notes.bringToFront()
            }
            // A dismissal makes the window of a scene that never opened.
            deps.closeNotesWindow = { [dismissWindow] in
                if AppWindow.notes.window?.isVisible == true {
                    dismissWindow(id: AppWindow.notes.rawValue)
                }
            }
        }
    }

    private static func describe(_ failure: RuntimeStartFailure) -> String {
        let terminals = Int(failure.hostTerminals)
        let pid = String(failure.hostPID)
        switch failure.hostKind {
        case .foreground:
            return String(localized: """
            The `kodosi host` command (process \(pid)) runs the earlier version. \
            Stop it in its terminal and start it again.
            """)
        case .background:
            return String(localized: """
            The earlier version of Kodosi still runs \(terminals) sessions in the background. \
            Restart it to use the update. Its sessions end.
            """)
        case .unknown:
            return failure.message
        }
    }
}
