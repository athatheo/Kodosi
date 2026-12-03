import Foundation
@preconcurrency import UserNotifications

final class NotificationService: UNNotificationServiceExtension {
    override func didReceive(
        _ request: UNNotificationRequest, withContentHandler contentHandler: @escaping (UNNotificationContent) -> Void,
    ) {
        guard let content = request.content.mutableCopy() as? UNMutableNotificationContent,
              let alert = SessionAlert(request.content.userInfo)
        else {
            contentHandler(request.content)
            return
        }
        let names = SessionNames.read()?.sessions[alert.session]
        if let names {
            content.title = names.name
            content.subtitle = names.computer ?? ""
        }
        content.body = alert.body(in: .app)
        content.threadIdentifier = names?.computerId ?? ""
        guard let pushed = KeptSessions(pushed: request.content.userInfo) else {
            contentHandler(content)
            return
        }
        nonisolated(unsafe) let deliver = contentHandler
        let center = UNUserNotificationCenter.current()
        center.getDeliveredNotifications { delivered in
            center.removeDeliveredNotifications(withIdentifiers: pushed.withdrawn(from: delivered.map(\.request)))
            // APNs badge 0 clears every delivered notification, so the server leaves it out.
            if content.badge == nil {
                center.setBadgeCount(0)
            }
            // iOS can end the extension once contentHandler runs, so this query awaits the removal.
            center.getDeliveredNotifications { _ in deliver(content) }
        }
    }
}

private extension Bundle {
    static let app = Bundle(url: Bundle.main.bundleURL.deletingLastPathComponent().deletingLastPathComponent()) ?? .main
}
