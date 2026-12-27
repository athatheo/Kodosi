import Foundation
import KodosiBridge
import KodosiDesign
import os
@preconcurrency import UserNotifications

/// The notifications of sessions that wait for the person, or whose program sent one. A session shows one at a time.
final class SessionNotifications {
    private enum Cue: String {
        case sound, banner, list
    }

    struct Shown {
        let identifier: String
        /// The run whose program sent it. Nil when the session itself waits for the person.
        let run: String?
        let delivery: Task<Void, Never>
    }

    nonisolated static let terminalKey = "terminal"
    private static let prefix = "terminal-"

    private let driver: any DesktopNotificationDriving
    private var sessions: [String: RuntimeSession] = [:]
    /// By session.
    private(set) var shown: [String: Shown] = [:]
    private var authorization: Task<Bool, any Error>?

    init(driver: any DesktopNotificationDriving) {
        self.driver = driver
    }

    /// Removes what the app left behind when it ended without a goodbye.
    func removeLeftovers() {
        Task { [weak self, driver] in
            let present = await driver.identifiers()
            guard let self else { return }
            let current = shown.values.map(\.identifier)
            driver.remove(identifiers: present.filter { $0.hasPrefix(Self.prefix) && !current.contains($0) })
        }
    }

    /// Takes the list of the sessions, and takes back each notification that the person no longer needs.
    func follow(_ sessions: [RuntimeSession]) {
        self.sessions = Dictionary(uniqueKeysWithValues: sessions.lazy.map { ($0.id, $0) })
        for (id, shown) in shown where !stands(id, run: shown.run) {
            withdraw(id)
        }
    }

    /// A session calls for the person, or a program in it sent them something.
    func receive(_ event: RuntimeEvent) {
        let run = event.string("runtimeIncarnationId")
        guard let id = event.string("sessionId"), let session = sessions[id], stands(id, run: run),
              let cue = event.string("cue").flatMap(Cue.init) else { return }
        withdraw(id)
        let heading = event.string("title").flatMap { $0.isEmpty || $0 == session.name ? nil : $0 }
        let body = run == nil ? session.alert : event.string("body").flatMap { $0.isEmpty ? nil : $0 }
        let content = UNMutableNotificationContent()
        content.title = session.name
        content.subtitle = [body == nil ? nil : heading, session.otherComputer].compactMap(\.self).joined(separator: " · ")
        content.body = body ?? heading ?? ""
        content.sound = cue == .sound ? .default : nil
        content.interruptionLevel = cue == .list ? .passive : .active
        content.threadIdentifier = session.hostDeviceId ?? ""
        content.userInfo = [Self.terminalKey: id]
        let request = UNNotificationRequest(identifier: Self.prefix + UUID().uuidString, content: content, trigger: nil)
        shown[id] = Shown(identifier: request.identifier, run: run, delivery: deliver(request))
    }

    func authorizationStatus() async -> UNAuthorizationStatus {
        await driver.authorizationStatus()
    }

    func requestAuthorization() async throws -> Bool {
        if let authorization { return try await authorization.value }
        let request = Task { [driver] in try await driver.requestAuthorization() }
        authorization = request
        defer { authorization = nil }
        return try await request.value
    }

    private func deliver(_ request: UNNotificationRequest) -> Task<Void, Never> {
        Task { [driver, authorization] in
            let allowed = switch await driver.authorizationStatus() {
            case .authorized, .provisional, .ephemeral: true
            // Wait for an existing prompt without requesting a new one.
            case .notDetermined: await (try? authorization?.value) == true
            default: false
            }
            guard allowed, !Task.isCancelled else { return }
            do { try await driver.add(request) } catch {
                Logger.app.warning("Terminal notification failed: \(error.localizedDescription)")
            }
            // It was taken back while it was on its way.
            if Task.isCancelled { driver.remove(identifiers: [request.identifier]) }
        }
    }

    private func withdraw(_ id: String) {
        guard let gone = shown.removeValue(forKey: id) else { return }
        gone.delivery.cancel()
        driver.remove(identifiers: [gone.identifier])
    }

    /// Whether the person needs it: the session waits for them, or they have not seen what this run of its program sent.
    private func stands(_ id: String, run: String?) -> Bool {
        guard let session = sessions[id], session.attention else { return false }
        return run.map { $0 == session.incarnationId } ?? (session.waiting != nil)
    }
}
