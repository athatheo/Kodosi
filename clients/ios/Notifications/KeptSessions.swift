import Foundation
import UserNotifications

/// Each push lists every session that still has an active notification; any delivered
/// notification omitted from the list was already seen on another device and should be withdrawn.
nonisolated struct KeptSessions {
    let sessions: Set<String>

    init(_ sessions: Set<String>) {
        self.sessions = sessions
    }

    init?(pushed userInfo: [AnyHashable: Any]) {
        guard let fields = userInfo["kodosi"] as? [String: Any], let pushed = fields["pushed"] as? [String] else { return nil }
        sessions = Set(pushed)
    }

    func withdrawn(from delivered: [UNNotificationRequest]) -> [String] {
        delivered.filter { request in
            SessionAlert(request.content.userInfo).map { !sessions.contains($0.session) } ?? false
        }.map(\.identifier)
    }

    func waiting(in delivered: [UNNotificationRequest]) -> Int {
        let alerts = delivered.compactMap { SessionAlert($0.content.userInfo) }
        return Set(alerts.filter { sessions.contains($0.session) && $0.state == "blocked" }.map(\.session)).count
    }
}
