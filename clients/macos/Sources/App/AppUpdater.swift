import AppKit
import KodosiBridge
import os

@MainActor
public protocol AppUpdateDriver: AnyObject {
    func setHandlers(
        willInstallOnQuit: @escaping @MainActor (_ critical: Bool, _ install: @escaping () -> Void) -> Void,
        willInstall: @escaping @MainActor () -> Void,
        aborted: @escaping @MainActor () -> Void,
    )
    func start() throws -> Bool
    func setAutomatic(_ automatic: Bool)
    func check()
    func checkInBackground()
}

@MainActor
final class NoopUpdateDriver: AppUpdateDriver {
    func setHandlers(
        willInstallOnQuit _: @escaping @MainActor (Bool, @escaping () -> Void) -> Void,
        willInstall _: @escaping @MainActor () -> Void,
        aborted _: @escaping @MainActor () -> Void,
    ) {}

    func start() throws -> Bool {
        false
    }

    func setAutomatic(_: Bool) {}
    func check() {}
    func checkInBackground() {}
}

@Observable
final class AppUpdater {
    private(set) var started = false
    private(set) var waiting = false
    private(set) var critical = false
    // Sparkle announces installation once, even if AppKit cancels the first
    // quit and the installer asks again. Only abort ends that installation.
    private var installing = false
    private var request: Task<Void, Never>?
    var restarting: Bool { installing || request != nil }
    private(set) var restartingQuietly = false
    var quiet = false {
        didSet { restartIfQuiet() }
    }

    var automatic = false {
        didSet {
            guard started, automatic != oldValue else { return }
            driver.setAutomatic(automatic)
            restartIfQuiet()
        }
    }

    let configured: Bool

    var canAct: Bool {
        started && request == nil && (!installing || waiting)
    }

    @ObservationIgnored private var install: (() -> Void)?
    @ObservationIgnored private let driver: any AppUpdateDriver
    @ObservationIgnored private let locallyQuiet: () -> Bool

    init(driver: any AppUpdateDriver, info: [String: Any] = Bundle.main.infoDictionary ?? [:], locallyQuiet: @escaping () -> Bool) {
        configured = (info["SUFeedURL"] as? String)?.hasPrefix("https://") == true
            && (info["SUPublicEDKey"] as? String)?.isEmpty == false
        self.driver = driver
        self.locallyQuiet = locallyQuiet
        driver.setHandlers(
            willInstallOnQuit: { [weak self] critical, install in
                self?.willInstallOnQuit(critical: critical, install: install)
            },
            willInstall: { [weak self] in
                self?.installing = true
            },
            aborted: { [weak self] in
                self?.updateAborted()
            },
        )
    }

    func start() {
        guard configured, !started else { return }
        do {
            automatic = try driver.start()
            started = true
        } catch {
            Logger.app.error("The updater did not start: \(error.localizedDescription)")
        }
    }

    func checkInBackground() {
        guard canAct, !waiting else { return }
        driver.checkInBackground()
    }

    var actionTitle: String {
        waiting ? String(localized: "Restart to Update") : String(localized: "Check for Updates")
    }

    func restart() {
        restart(quietly: false)
    }

    private func restart(quietly: Bool) {
        guard canAct else { return }
        guard let install else { return driver.check() }
        restartingQuietly = quietly
        // A modal can open while the installer is sending its quit event.
        // AppKit can reject it without calling applicationShouldTerminate.
        request = Task { [weak self] in
            try? await Task.sleep(for: .seconds(30))
            guard !Task.isCancelled else { return }
            self?.restartCancelled()
        }
        install()
    }

    func terminationRequested() {
        request?.cancel()
    }

    func restartCancelled() {
        terminationRequested()
        request = nil
        restartingQuietly = false
    }

    var canRestartQuietly: Bool {
        automatic && quiet && locallyQuiet()
    }

    /// A cancelled app quit keeps Sparkle's pending install available. A
    /// failed update cycle invalidates its handler and requires a new check.
    private func updateAborted() {
        install = nil
        installing = false
        waiting = false
        critical = false
        restartCancelled()
    }

    private func restartIfQuiet() {
        guard canAct, waiting, canRestartQuietly else { return }
        restart(quietly: true)
    }

    private func willInstallOnQuit(critical: Bool, install: @escaping () -> Void) {
        self.install = install
        self.critical = critical
        waiting = true
        restartIfQuiet()
    }
}
