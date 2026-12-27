import AppKit
import KodosiBridge
import KodosiDesign
import KodosiKit
import os
@preconcurrency import UserNotifications

final class AppDelegate: NSObject, NSApplicationDelegate, UNUserNotificationCenterDelegate {
    static let minimumWindowSize = NSSize(width: 760, height: 540)

    private static let windowChromeSettle: TimeInterval = 0.3
    private static let shutdownDeadline: TimeInterval = 12
    private static let reopensQuietly = "reopensQuietly"
    private static let quietReopenWithin: TimeInterval = 120

    private var terminating = false
    private var terminationReplied = false
    private var quitChosen = false

    let storageBootstrap: RuntimeStorageBootstrap
    let dependencies: AppDependencies
    private let desktopPointer = LocalDesktopPointer()
    private lazy var sharingQuestions = SharingQuestions(
        approvals: dependencies.approvals, defaults: storageBootstrap.defaults,
    ) { [dependencies] window in dependencies.windows.question = AppWindow(window) }

    override init() {
        TerminalFonts.load()
        do {
            #if DEBUG
                try DebugBackendConfiguration.resolve(
                    info: Bundle.main.infoDictionary ?? [:],
                )?.install()
            #endif
            let bootstrap = try RuntimeStorageBootstrap.resolve()
            storageBootstrap = bootstrap
            dependencies = AppDependencies(
                defaults: bootstrap.defaults,
                storageBootstrap: bootstrap,
                updateDriver: DesktopApp.makeUpdateDriver(),
            )
            super.init()
        } catch {
            fatalError("Kodosi startup storage validation failed: \(error.localizedDescription)")
        }
    }

    func applicationDidFinishLaunching(_: Notification) {
        guard prepareApp() else { return }
        UNUserNotificationCenter.current().delegate = self
        SystemPresenceSignals.observe(dependencies.presence)
        sharingQuestions.start()
        desktopPointer.follow(dependencies)
        dependencies.look.watch()
        dependencies.windows.watch()
        dependencies.start()
        if !storageBootstrap.isIsolated {
            if dependencies.updater.configured {
                dependencies.updater.start()
                warnWhenUpdatesCannotInstall()
            }
            if CommandLineTool.installed {
                CommandLineTool.linked = CommandLineTool.keepLinked()
            }
        }
        let isRunning = dependencies.runtime.isRunning
        Logger.app.info("App launched. Runtime running: \(isRunning)")

        let stopped = storageBootstrap.defaults.double(forKey: Self.reopensQuietly)
        storageBootstrap.defaults.removeObject(forKey: Self.reopensQuietly)
        if abs(Date().timeIntervalSince1970 - stopped) < Self.quietReopenWithin {
            NSApp.hide(nil)
        }
        DispatchQueue.main.asyncAfter(deadline: .now() + Self.windowChromeSettle) {
            self.ensureWindowOnAvailableScreen()
        }
    }

    private func prepareApp() -> Bool {
        var preferences: UnsafePointer<CChar>?
        var role = kodosi_prepare({ @Sendable _, _, _ in
            Task { @MainActor in AppWindow.main.bringToFront() }
        }, nil, &preferences)
        if role == KODOSI_APP_SECONDARY {
            role = Array("{}".utf8).withUnsafeBufferPointer {
                kodosi_forward_activation($0.baseAddress, UInt($0.count))
            }
            if role == KODOSI_APP_FORWARDED { exit(EXIT_SUCCESS) }
        }
        guard role == KODOSI_APP_OWNER else {
            dependencies.fail(RuntimeStartFailure.last())
            return false
        }
        return true
    }

    private func warnWhenUpdatesCannotInstall() {
        let path = Bundle.main.bundlePath
        if path.hasPrefix("/Volumes/") || path.contains("/AppTranslocation/") {
            dependencies.show(String(localized: "Move Kodosi to Applications and open it again. Kodosi cannot update itself here."))
        }
    }

    private func ensureWindowOnAvailableScreen() {
        guard let mainScreen = NSScreen.main, let window = AppWindow.main.window else { return }
        let corrected = Self.correctedWindowFrame(
            window.frame,
            visibleFrames: NSScreen.screens.map(\.visibleFrame),
            mainVisibleFrame: mainScreen.visibleFrame,
        )
        guard corrected != window.frame else { return }
        window.setFrame(corrected, display: true, animate: false)
    }

    func applicationShouldTerminate(_ application: NSApplication) -> NSApplication.TerminateReply {
        if terminating {
            return .terminateLater
        }
        let chosen = quitChosen
        quitChosen = false
        dependencies.updater.terminationRequested()
        let stopsHost = !dependencies.hostForeground
        let local = dependencies.sessions.entries.count(where: { $0.kind == .local })
        let restarting = dependencies.updater.restarting
        let stops = dependencies.restartStops
        let listening = dependencies.listener.busy || (stopsHost && dependencies.listener.recordingOnHost)
        if dependencies.updater.restartingQuietly {
            guard stopsHost, dependencies.updater.canRestartQuietly else {
                dependencies.updater.restartCancelled()
                return .terminateCancel
            }
            terminating = true
            Task {
                await dependencies.saveWriting()
                // Keep the app connected until the host commits. A refusal must
                // leave windows, drafts, subscriptions and the updater usable.
                guard dependencies.updater.canRestartQuietly,
                      await HostStopResult.stopHost(force: false, update: true) == .accepted
                else {
                    terminating = false
                    dependencies.updater.restartCancelled()
                    application.reply(toApplicationShouldTerminate: false)
                    return
                }
                storageBootstrap.defaults.set(Date().timeIntervalSince1970, forKey: Self.reopensQuietly)
                shutDown(application, stopsHost: false, restarting: true)
            }
            return .terminateLater
        }
        let guiding = PrivacyGuide.shared.isActive && !restarting
        if !chosen, !storageBootstrap.isIsolated,
           !Self.systemQuits(NSAppleEventManager.shared().currentAppleEvent, guiding: guiding),
           let warning = Self.quitWarning(
               restarting: restarting,
               stopsHost: stopsHost,
               restartStops: stops,
               localSessions: local,
               dosiWorkingHere: dependencies.dosi.status.worksHere,
               recording: listening,
           )
        {
            let alert = NSAlert()
            alert.messageText = warning.title
            alert.informativeText = warning.message
            alert.alertStyle = .warning
            alert.addButton(withTitle: String(localized: "Cancel"))
            alert.addButton(withTitle: warning.confirm)
            guard alert.runModal() == .alertSecondButtonReturn else {
                dependencies.updater.restartCancelled()
                return .terminateCancel
            }
        }
        terminating = true
        shutDown(application, stopsHost: stopsHost, restarting: restarting)
        return .terminateLater
    }

    private func shutDown(_ application: NSApplication, stopsHost: Bool, restarting: Bool) {
        desktopPointer.stop()
        Task { [weak self] in
            guard let self else { return }
            await dependencies.saveWriting()
            if let session = dependencies.sessions.usingApp {
                await dependencies.canvas.desktop(session).endBeforeQuit()
            }
            await dependencies.listener.end(within: .seconds(3))
            dependencies.shutdown { [weak self] in
                Task {
                    if stopsHost {
                        _ = await HostStopResult.stopHost(force: true, update: restarting)
                    }
                    self?.finishTermination(application)
                }
            }
        }
        DispatchQueue.main.asyncAfter(deadline: .now() + Self.shutdownDeadline) { [weak self] in
            guard let self, !terminationReplied else { return }
            Logger.app.error("Runtime shutdown exceeded its deadline; quitting anyway.")
            finishTermination(application)
        }
    }

    struct QuitWarning: Equatable {
        let title: String
        let message: String
        let confirm: String
    }

    static func quitWarning(
        restarting: Bool,
        stopsHost: Bool,
        restartStops: Int,
        localSessions: Int,
        dosiWorkingHere: Bool,
        recording: Bool,
    ) -> QuitWarning? {
        var parts: [String] = []
        if restarting {
            if stopsHost, restartStops > 0 {
                parts.append(String(localized: "\(restartStops) running programs stop."))
            }
        } else if stopsHost, localSessions > 0 {
            parts.append(String(localized: "\(localSessions) sessions on this Mac stop. They start again when Kodosi opens."))
        }
        if let note = workQuitNote(stopsHost: stopsHost, workingHere: dosiWorkingHere, recording: recording) {
            parts.append(note)
        }
        guard !parts.isEmpty else { return nil }
        return QuitWarning(
            title: restarting ? String(localized: "Restart Kodosi to update?") : String(localized: "Quit Kodosi?"),
            message: parts.joined(separator: " "),
            confirm: restarting ? String(localized: "Restart") : String(localized: "Quit"),
        )
    }

    static func workQuitNote(stopsHost: Bool, workingHere: Bool, recording: Bool) -> String? {
        if recording {
            return String(localized: "Recording stops.")
        }
        if stopsHost, workingHere {
            return String(localized: "Dosi's work on this Mac stops.")
        }
        return nil
    }

    static func systemQuits(_ event: NSAppleEventDescriptor?, guiding: Bool) -> Bool {
        if guiding {
            return true
        }
        guard let reason = event?.attributeDescriptor(forKeyword: AEKeyword(kAEQuitReason)) else { return false }
        return [kAEShutDown, kAERestart, kAEReallyLogOut].contains(reason.typeCodeValue)
    }

    private func finishTermination(_ application: NSApplication) {
        guard !terminationReplied else { return }
        terminationReplied = true
        application.reply(toApplicationShouldTerminate: true)
    }

    func applicationWillTerminate(_: Notification) {
        kodosi_close_app()
        do {
            try (storageBootstrap.defaults as? EphemeralUserDefaults)?.cleanUp()
        } catch {
            Logger.app.error("Isolated preferences cleanup failed: \(error.localizedDescription)")
        }
    }

    func applicationDockMenu(_: NSApplication) -> NSMenu? {
        guard dependencies.notes.notebook != nil else { return nil }
        let menu = NSMenu()
        menu.addItem(withTitle: String(localized: "Open Notes"), action: #selector(openNotesFromDock), keyEquivalent: "").target = self
        return menu
    }

    @objc private func openNotesFromDock(_: NSMenuItem) {
        dependencies.openNotes()
    }

    func applicationShouldHandleReopen(_: NSApplication, hasVisibleWindows _: Bool) -> Bool {
        if AppWindow.main.window?.isVisible != true {
            dependencies.windows.showMain()
        }
        return true
    }

    func applicationShouldTerminateAfterLastWindowClosed(_: NSApplication) -> Bool {
        if asksToKeepRunning {
            askToKeepRunning()
        }
        return !dependencies.settings.keepRunning
    }

    private var asksToKeepRunning: Bool {
        !dependencies.settings.keepRunningChosen && !dependencies.hostForeground
            && dependencies.sessions.entries.contains { $0.kind == .local }
    }

    private func askToKeepRunning() {
        let alert = NSAlert()
        alert.messageText = String(localized: "Keep Kodosi running when you close the window?")
        let stopsHost = !dependencies.hostForeground
        let listening = dependencies.listener.busy || (stopsHost && dependencies.listener.recordingOnHost)
        var lines = [
            String(localized: "Your sessions keep running, and Kodosi stays in the menu bar."),
            String(localized: "If Kodosi quits, your sessions stop, and start again when it opens."),
        ]
        if let note = Self.workQuitNote(stopsHost: stopsHost, workingHere: dependencies.dosi.status.worksHere, recording: listening) {
            lines.append(note)
        }
        lines.append(String(localized: "You can change it later in Settings."))
        alert.informativeText = lines.joined(separator: " ")
        alert.addButton(withTitle: String(localized: "Keep running"))
        alert.addButton(withTitle: String(localized: "Quit Kodosi"))
        NSApp.activate(ignoringOtherApps: true)
        let keeps = alert.runModal() == .alertFirstButtonReturn
        dependencies.settings.keepRunning = keeps
        dependencies.settings.keepRunningChosen = true
        quitChosen = !keeps
    }

    func application(_: NSApplication, open urls: [URL]) {
        for url in urls {
            guard let session = SessionLink.session(in: url) else {
                Logger.app.warning("Ignored unsupported deep link: \(url)")
                continue
            }
            dependencies.asked = .link(session)
            dependencies.windows.showMain()
        }
    }

    func userNotificationCenter(
        _: UNUserNotificationCenter,
        willPresent notification: UNNotification,
    ) async -> UNNotificationPresentationOptions {
        let content = notification.request.content
        if content.interruptionLevel == .passive {
            return [.list]
        }
        return content.sound == nil ? [.banner, .list] : [.banner, .list, .sound]
    }

    func userNotificationCenter(
        _: UNUserNotificationCenter,
        didReceive response: UNNotificationResponse,
    ) async {
        guard response.actionIdentifier == UNNotificationDefaultActionIdentifier else { return }
        dependencies.windows.showMain()
        if let session = response.notification.request.content.userInfo[SessionNotifications.terminalKey] as? String {
            dependencies.workbench.closeOverlays()
            dependencies.workbench.section = .sessions
            dependencies.asked = .notification(session, until: .now + .seconds(30))
        }
    }

    static func correctedWindowFrame(
        _ frame: NSRect,
        visibleFrames: [NSRect],
        mainVisibleFrame: NSRect,
    ) -> NSRect {
        let center = NSPoint(x: frame.midX, y: frame.midY)
        let attachedVisibleFrame = visibleFrames.first(where: { $0.contains(center) })
        let targetVisibleFrame = attachedVisibleFrame ?? mainVisibleFrame
        let width = min(max(frame.width, minimumWindowSize.width), targetVisibleFrame.width)
        let height = min(max(frame.height, minimumWindowSize.height), targetVisibleFrame.height)

        if attachedVisibleFrame != nil, width == frame.width, height == frame.height {
            return frame
        }

        let targetCenter = attachedVisibleFrame == nil
            ? NSPoint(x: targetVisibleFrame.midX, y: targetVisibleFrame.midY)
            : center
        let x = min(
            max(targetCenter.x - width / 2, targetVisibleFrame.minX),
            targetVisibleFrame.maxX - width,
        )
        let y = min(
            max(targetCenter.y - height / 2, targetVisibleFrame.minY),
            targetVisibleFrame.maxY - height,
        )
        return NSRect(x: x, y: y, width: width, height: height)
    }
}
