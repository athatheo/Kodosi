import AppKit
import AVFAudio
import KodosiDesign
import SwiftUI
import UserNotifications

struct PermissionsGroup: View {
    @Environment(\.theme) private var theme
    @State private var notifications: UNAuthorizationStatus?

    var body: some View {
        ListGroup(title: "Permissions", footer: "Programs in your terminals have the permissions that you give Kodosi.") {
            FullDiskAccessRow()
            GrantRow(pane: .accessibility, title: Self.deviceControl,
                     use: String(localized: "Lets programs in your terminals control apps"), symbol: .accessibility,
                     tint: TileTint.teal, identifier: "settings.permissions.accessibility") { Privacy.accessibility }
            GrantRow(pane: .screenRecording, title: String(localized: "Screen & System Audio Recording"),
                     use: String(localized: "Lets programs in your terminals see the screen"), symbol: .recording,
                     tint: TileTint.purple, identifier: "settings.permissions.screenRecording") { Privacy.screenRecording }
            ListRow(String(localized: "App Management"), subtitle: String(localized: "Lets programs in your terminals change other apps"),
                    symbol: .notifyOk, tint: TileTint.blue)
            {
                Button("Open Settings…") { PrivacyGuide.shared.show(.appManagement, theme: theme) }
                    .buttonStyle(.kodosi(.secondary, size: .small))
                    .accessibilityIdentifier("settings.permissions.appManagement")
            }
            MicrophoneRow()
            ListRow(String(localized: "Local Network"), subtitle: String(localized: "Lets Kodosi reach and wake your other computers on this network"),
                    symbol: .machines, tint: TileTint.green)
            {
                Button("Open Settings…") { Privacy.open(.localNetwork) }
                    .buttonStyle(.kodosi(.secondary, size: .small))
                    .accessibilityIdentifier("settings.permissions.localNetwork")
            }
            ListRow(String(localized: "Notifications"), subtitle: notificationsLine, symbol: .bell, tint: TileTint.red) {
                switch notifications {
                case nil:
                    EmptyView()
                case .notDetermined:
                    Button("Allow") {
                        Task {
                            _ = try? await UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound])
                            await refresh()
                        }
                    }
                    .buttonStyle(.kodosi(.secondary, size: .small))
                    .accessibilityIdentifier("settings.permissions.notifications")
                default:
                    Button("Open Settings…") { Privacy.openNotifications() }
                        .buttonStyle(.kodosi(.secondary, size: .small))
                        .accessibilityIdentifier("settings.permissions.notifications")
                }
            }
        }
        .task { await refresh() }
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in
            Task { await refresh() }
        }
    }

    static var deviceControl: String {
        if #available(macOS 27, *) {
            String(localized: "Device Control and Data Access")
        } else {
            String(localized: "Accessibility")
        }
    }

    private var notificationsLine: String? {
        switch notifications {
        case nil: nil
        case .notDetermined: String(localized: "When an agent needs you, finishes or fails")
        case .denied: String(localized: "Off")
        default: String(localized: "On")
        }
    }

    private func refresh() async {
        notifications = await UNUserNotificationCenter.current().notificationSettings().authorizationStatus
    }
}

struct FullDiskAccessRow: View {
    @Environment(\.theme) private var theme
    @State private var granted = Privacy.fullDiskAccess

    var body: some View {
        ListRow(String(localized: "Full Disk Access"),
                subtitle: granted ? String(localized: "On") : String(localized: "Lets Kodosi copy sign-ins from Safari and other browsers"),
                symbol: .drive, tint: TileTint.graphite)
        {
            if !granted {
                Button("Allow…") { PrivacyGuide.shared.show(.fullDiskAccess, theme: theme) }
                    .buttonStyle(.kodosi(.secondary, size: .small))
                    .accessibilityIdentifier("settings.permissions.fullDiskAccess")
            }
        }
        .onAppear { granted = Privacy.fullDiskAccess }
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in
            granted = Privacy.fullDiskAccess
        }
    }
}

private struct MicrophoneRow: View {
    @State private var permission = AVAudioApplication.shared.recordPermission

    private var subtitle: String {
        switch permission {
        case .granted: String(localized: "On")
        case .denied: String(localized: "Off")
        default: String(localized: "Lets you talk in chats and Dosi listen to calls")
        }
    }

    var body: some View {
        ListRow(String(localized: "Microphone"), subtitle: subtitle, symbol: .mic, tint: TileTint.orange) {
            switch permission {
            case .undetermined:
                Button("Allow") {
                    Task {
                        _ = await AVAudioApplication.requestRecordPermission()
                        permission = AVAudioApplication.shared.recordPermission
                    }
                }
                .buttonStyle(.kodosi(.secondary, size: .small))
                .accessibilityIdentifier("settings.permissions.microphone")
            case .denied:
                Button("Open Settings…") { Privacy.open(.microphone) }
                    .buttonStyle(.kodosi(.secondary, size: .small))
                    .accessibilityIdentifier("settings.permissions.microphone")
            default:
                EmptyView()
            }
        }
        .onAppear { permission = AVAudioApplication.shared.recordPermission }
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in
            permission = AVAudioApplication.shared.recordPermission
        }
    }
}

private struct GrantRow: View {
    @Environment(\.theme) private var theme
    let pane: Privacy.Pane
    let title: String
    let use: String
    let symbol: KodosiIcon
    let tint: Color
    let identifier: String
    let granted: () -> Bool
    @State private var on = false

    var body: some View {
        ListRow(title, subtitle: on ? String(localized: "On") : use, symbol: symbol, tint: tint) {
            if !on {
                Button("Allow…") { PrivacyGuide.shared.show(pane, theme: theme) }
                    .buttonStyle(.kodosi(.secondary, size: .small))
                    .accessibilityIdentifier(identifier)
            }
        }
        .onAppear { on = granted() }
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in
            on = granted()
        }
    }
}
