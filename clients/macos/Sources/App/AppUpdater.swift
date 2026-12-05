import AppKit
import KodosiBridge
import os

@MainActor
public protocol AppUpdateDriver: AnyObject {
    func setHandlers(
        willInstallOnQuit: @escaping @MainActor (_ critical: Bool, _ install: @escaping () -> Void) -> Void,
        willInstall: @escaping @MainActor () -> Void,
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
    private(set) var restarting = false
    private(set) var restartingQuietly = false
    var quiet = false {
        didSet { restartIfQuiet() }
    }

    var automatic = false {
        didSet {
            if configured {
                driver.setAutomatic(automatic)
            }
        }
    }

    let configured: Bool = {
        let info = Bundle.main.infoDictionary ?? [:]
        return (info["SUFeedURL"] as? String)?.hasPrefix("https://") == true
            && (info["SUPublicEDKey"] as? String)?.isEmpty == false
    }()

    @ObservationIgnored private var install: (() -> Void)?
    @ObservationIgnored private let driver: any AppUpdateDriver

    init(driver: any AppUpdateDriver = NoopUpdateDriver()) {
        self.driver = driver
        driver.setHandlers(
            willInstallOnQuit: { [weak self] critical, install in
                self?.willInstallOnQuit(critical: critical, install: install)
            },
            willInstall: { [weak self] in
                self?.restarting = true
            },
        )
    }

    func start() {
        guard configured else { return }
        do {
            automatic = try driver.start()
            started = true
        } catch {
            Logger.app.error("The updater did not start: \(error.localizedDescription)")
        }
    }

    func check() {
        guard started else { return }
        driver.check()
    }

    func checkInBackground() {
        guard started, !waiting else { return }
        driver.checkInBackground()
    }

    var actionTitle: String {
        waiting ? String(localized: "Restart to Update") : String(localized: "Check for Updates")
    }

    func restart() {
        guard let install else { return check() }
        restarting = true
        install()
    }

    func restartCancelled() {
        restarting = false
        restartingQuietly = false
    }

    private func restartIfQuiet() {
        guard automatic, quiet, waiting, !restarting, install != nil else { return }
        restartingQuietly = true
        restart()
    }

    private func willInstallOnQuit(critical: Bool, install: @escaping () -> Void) {
        self.install = install
        self.critical = critical
        waiting = true
        restartIfQuiet()
    }
}
