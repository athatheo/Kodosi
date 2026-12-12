@testable import KodosiDesktopCore
import Testing

@MainActor
private final class UpdateDriver: AppUpdateDriver {
    var ready: ((Bool, @escaping () -> Void) -> Void)?
    var abort: (() -> Void)?
    var checks = 0
    var installs = 0

    func setHandlers(
        willInstallOnQuit: @escaping @MainActor (Bool, @escaping () -> Void) -> Void,
        willInstall _: @escaping @MainActor () -> Void,
        aborted: @escaping @MainActor () -> Void,
    ) {
        ready = willInstallOnQuit
        abort = aborted
    }

    func start() throws -> Bool {
        true
    }

    func setAutomatic(_: Bool) {}
    func check() {
        checks += 1
    }

    func checkInBackground() {
        checks += 1
    }

    func stage() {
        ready?(true) { [weak self] in self?.installs += 1 }
    }

    func started() -> AppUpdater {
        let updater = AppUpdater(driver: self, info: ["SUFeedURL": "https://example.com", "SUPublicEDKey": "test"])
        updater.start()
        return updater
    }
}

@MainActor
@Test func `ready update installs once and an aborted cycle can check again`() {
    let driver = UpdateDriver()
    let updater = driver.started()
    driver.stage()
    #expect(updater.critical && updater.waiting)
    updater.checkInBackground()
    updater.restart()
    updater.restart()
    #expect(driver.installs == 1 && driver.checks == 0)
    driver.abort?()
    #expect(!updater.waiting && !updater.restarting && !updater.critical)
    updater.restart()
    #expect(driver.checks == 1 && driver.installs == 1)
}

@MainActor
@Test func `quiet update checks again when termination arrives`() {
    let driver = UpdateDriver()
    let updater = driver.started()
    driver.stage()
    #expect(driver.installs == 0)
    updater.quiet = true
    #expect(driver.installs == 1 && updater.restartingQuietly)
    #expect(updater.canFinishQuietRestart(stops: 0, listening: false, working: false))
    #expect(!updater.canFinishQuietRestart(stops: 1, listening: false, working: false))
    #expect(!updater.canFinishQuietRestart(stops: 0, listening: true, working: false))
    #expect(!updater.canFinishQuietRestart(stops: 0, listening: false, working: true))
    updater.quiet = false
    #expect(!updater.canFinishQuietRestart(stops: 0, listening: false, working: false))
    updater.restartCancelled()
    updater.automatic = false
    updater.quiet = true
    #expect(updater.waiting && !updater.restarting && driver.installs == 1)
    updater.restart()
    #expect(!updater.restartingQuietly && driver.installs == 2)
}
