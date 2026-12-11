import KodosiBridge
import Observation
import os
import UIKit
import UserNotifications

@Observable
final class PushNotifications: NSObject, UNUserNotificationCenterDelegate {
    enum Permission { case unknown, notAsked, allowed, denied }

    private static let enabledKey = "notifications.enabled"
    private static let logger = Logger(subsystem: "com.kodosi.mobile", category: "push")

    private(set) var permission = Permission.unknown
    var enabled = UserDefaults.standard.object(forKey: enabledKey) as? Bool ?? true {
        didSet {
            UserDefaults.standard.set(enabled, forKey: Self.enabledKey)
            if enabled {
                refresh(registering: true)
            } else {
                UIApplication.shared.unregisterForRemoteNotifications()
                if ready {
                    commands.perform("push.unregister")
                }
                forgetDelivered()
            }
        }
    }

    var opened: String?

    @ObservationIgnored private let commands: CommandSink
    @ObservationIgnored private var ready = false
    @ObservationIgnored private var asking = false
    @ObservationIgnored private var names: SessionNames?
    @ObservationIgnored private var lastSettled: (attention: Set<String>, waiting: Int)?

    init(commands: CommandSink) {
        self.commands = commands
        super.init()
        UNUserNotificationCenter.current().delegate = self
    }

    func accountChanged(ready: Bool) {
        self.ready = ready
        lastSettled = nil
        if ready {
            if !enabled {
                commands.perform("push.unregister")
            }
            refresh(registering: true)
        } else {
            names = nil
            SessionNames.forget()
        }
    }

    /// Reads what iOS allows now, whether or not the person wants notifications on this device.
    func refresh() {
        lastSettled = nil
        refresh(registering: false)
    }

    /// iOS asks the person once, so Kodosi asks when they have seen an agent that it tells them about.
    func askOnce() {
        guard ready, enabled, permission == .notAsked, !asking else { return }
        asking = true
        Task {
            let center = UNUserNotificationCenter.current()
            _ = try? await center.requestAuthorization(options: [.alert, .sound, .badge])
            await apply(center.notificationSettings().authorizationStatus, registering: false)
            asking = false
        }
    }

    func current() async -> Permission {
        await apply(UNUserNotificationCenter.current().notificationSettings().authorizationStatus, registering: false)
        return permission
    }

    func forgetDelivered() {
        lastSettled = nil
        let center = UNUserNotificationCenter.current()
        center.removeAllDeliveredNotifications()
        Task { try? await center.setBadgeCount(0) }
    }

    private func refresh(registering: Bool) {
        Task {
            await apply(UNUserNotificationCenter.current().notificationSettings().authorizationStatus, registering: registering)
        }
    }

    private func apply(_ status: UNAuthorizationStatus, registering: Bool) {
        switch status {
        case .authorized, .provisional, .ephemeral:
            if ready, enabled, registering || permission != .allowed {
                UIApplication.shared.registerForRemoteNotifications()
            }
            permission = .allowed
        case .denied:
            if ready, enabled, permission != .denied {
                commands.perform("push.unregister")
            }
            permission = .denied
        case .notDetermined:
            permission = .notAsked
        @unknown default:
            permission = .unknown
        }
    }

    func received(token: Data) {
        guard ready, enabled, permission == .allowed else { return }
        commands.perform("push.register", [
            "platform": .string("apns"),
            "token": .string(token.map { String(format: "%02x", $0) }.joined()),
            "environment": .string(Self.environment),
        ])
    }

    func failed(_ error: any Error) {
        Self.logger.error("This device got no push token: \(error.localizedDescription, privacy: .public)")
    }

    func remember(_ sessions: [RuntimeSession]) {
        guard ready else { return }
        var known = SessionNames()
        for session in sessions where session.isOwner {
            known.sessions[session.id] = SessionNames.Entry(
                name: session.name, computer: session.hostName, computerId: session.hostDeviceId,
            )
        }
        guard known != names else { return }
        names = known
        known.write()
    }

    func settle(_ sessions: [RuntimeSession]) {
        guard enabled else { return }
        let attention = Set(sessions.filter(\.attention).map(\.id))
        let waiting = SessionCatalog.unseenWaits(sessions)
        if let lastSettled, lastSettled.attention == attention, lastSettled.waiting == waiting {
            return
        }
        lastSettled = (attention, waiting)
        let marked = KeptSessions(attention)
        Task {
            let center = UNUserNotificationCenter.current()
            let delivered = await center.deliveredNotifications()
            guard enabled, lastSettled?.attention == attention, lastSettled?.waiting == waiting else { return }
            center.removeDeliveredNotifications(withIdentifiers: marked.withdrawn(from: delivered.map(\.request)))
            try? await center.setBadgeCount(waiting)
        }
    }

    static func takeBack(keeping pushed: KeptSessions, countsBadge: Bool) async -> Bool {
        let center = UNUserNotificationCenter.current()
        let delivered = await center.deliveredNotifications().map(\.request)
        let withdrawn = pushed.withdrawn(from: delivered)
        center.removeDeliveredNotifications(withIdentifiers: withdrawn)
        if countsBadge {
            try? await center.setBadgeCount(pushed.waiting(in: delivered))
        }
        return !withdrawn.isEmpty
    }

    /// UIKit terminates the app when these delegate callbacks complete off the main thread.
    func userNotificationCenter(
        _: UNUserNotificationCenter, willPresent _: UNNotification,
    ) async -> UNNotificationPresentationOptions {
        []
    }

    func userNotificationCenter(_: UNUserNotificationCenter, didReceive response: UNNotificationResponse) async {
        guard let session = SessionAlert(response.notification.request.content.userInfo)?.session else { return }
        opened = session
    }

    private static var environment: String {
        #if targetEnvironment(simulator)
            return "development"
        #else
            guard let url = Bundle.main.url(forResource: "embedded", withExtension: "mobileprovision"),
                  let text = (try? Data(contentsOf: url)).flatMap({ String(data: $0, encoding: .isoLatin1) }),
                  let start = text.range(of: "<plist"), let end = text.range(of: "</plist>"),
                  let profile = try? PropertyListSerialization.propertyList(
                      from: Data(text[start.lowerBound ..< end.upperBound].utf8), format: nil,
                  ) as? [String: Any],
                  let value = (profile["Entitlements"] as? [String: Any])?["aps-environment"] as? String
            else { return "production" }
            return value
        #endif
    }
}

final class AppDelegate: NSObject, UIApplicationDelegate {
    weak static var push: PushNotifications?

    func application(_: UIApplication, didRegisterForRemoteNotificationsWithDeviceToken deviceToken: Data) {
        Self.push?.received(token: deviceToken)
    }

    func application(_: UIApplication, didFailToRegisterForRemoteNotificationsWithError error: any Error) {
        Self.push?.failed(error)
    }

    func application(
        _ application: UIApplication, didReceiveRemoteNotification userInfo: [AnyHashable: Any],
    ) async -> UIBackgroundFetchResult {
        guard Self.push?.enabled != false, SessionAlert(userInfo) == nil, let pushed = KeptSessions(pushed: userInfo) else { return .noData }
        let changed = await PushNotifications.takeBack(keeping: pushed, countsBadge: application.applicationState != .active)
        return changed ? .newData : .noData
    }
}
