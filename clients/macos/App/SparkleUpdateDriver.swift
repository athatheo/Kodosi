import Foundation
import KodosiDesktopCore
import Sparkle

@MainActor
final class SparkleUpdateDriver: NSObject, AppUpdateDriver, SPUUpdaterDelegate {
    private var onWillInstallOnQuit: (@MainActor (Bool, @escaping () -> Void) -> Void)?
    private var onWillInstall: (@MainActor () -> Void)?
    private var onAbort: (@MainActor () -> Void)?
    private lazy var controller = SPUStandardUpdaterController(
        startingUpdater: false, updaterDelegate: self, userDriverDelegate: nil,
    )

    func setHandlers(
        willInstallOnQuit: @escaping @MainActor (Bool, @escaping () -> Void) -> Void,
        willInstall: @escaping @MainActor () -> Void,
        aborted: @escaping @MainActor () -> Void,
    ) {
        onWillInstallOnQuit = willInstallOnQuit
        onWillInstall = willInstall
        onAbort = aborted
    }

    func start() throws -> Bool {
        try controller.updater.start()
        return controller.updater.automaticallyDownloadsUpdates
    }

    func setAutomatic(_ automatic: Bool) {
        controller.updater.automaticallyDownloadsUpdates = automatic
    }

    func check() {
        controller.checkForUpdates(nil)
    }

    func checkInBackground() {
        controller.updater.checkForUpdatesInBackground()
    }

    func updater(_: SPUUpdater, willInstallUpdateOnQuit item: SUAppcastItem,
                 immediateInstallationBlock: @escaping () -> Void) -> Bool
    {
        guard let onWillInstallOnQuit else { return false }
        onWillInstallOnQuit(item.isCriticalUpdate, immediateInstallationBlock)
        return true
    }

    func updater(_: SPUUpdater, didAbortWithError _: any Error) {
        onAbort?()
    }

    func updater(_: SPUUpdater, willInstallUpdate _: SUAppcastItem) {
        onWillInstall?()
    }
}
