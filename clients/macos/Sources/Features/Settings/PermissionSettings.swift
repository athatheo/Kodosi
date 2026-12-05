import AppKit
import AVFAudio
import KodosiDesign
import SwiftUI
import UserNotifications

struct PermissionsGroup: View {
    @Environment(\.theme) private var theme
    @State private var notifications: UNAuthorizationStatus?
    @State private var accessibility: Bool?
    @State private var screenRecording: Bool?

    var body: some View {
        ListGroup(title: "Permissions", footer: "Programs in your terminals have the permissions that you give Kodosi.") {
            FullDiskAccessRow()
            GrantRow(pane: .accessibility, title: Self.deviceControl,
                     use: String(localized: "Lets Kodosi and programs in your terminals control this Mac"), symbol: .accessibility,
                     tint: TileTint.teal, identifier: "settings.permissions.accessibility", granted: accessibility)
            GrantRow(pane: .screenRecording, title: String(localized: "Screen & System Audio Recording"),
                     use: String(localized: "Lets Kodosi and programs in your terminals see the screen"), symbol: .recording,
                     tint: TileTint.purple, identifier: "settings.permissions.screenRecording", granted: screenRecording)
            ListRow(String(localized: "App Management"), subtitle: String(localized: "Lets programs in your terminals change other apps"),
                    symbol: .notifyOk, tint: TileTint.blue)
            {
                Button("Open System Settings") { PrivacyGuide.shared.show(.appManagement, theme: theme) }
                    .buttonStyle(.kodosi(.secondary, size: .small))
                    .accessibilityIdentifier("settings.permissions.appManagement")
            }
            MicrophoneRow()
            ListRow(String(localized: "Local Network"), subtitle: String(localized: "Lets Kodosi reach and wake your other computers on this network"),
                    symbol: .machines, tint: TileTint.green)
            {
                Button("Open System Settings") { Privacy.open(.localNetwork) }
                    .buttonStyle(.kodosi(.secondary, size: .small))
                    .accessibilityIdentifier("settings.permissions.localNetwork")
            }
            ListRow(String(localized: "Notifications"), subtitle: notificationsLine, symbol: .bell, tint: TileTint.red) {
                switch notifications {
                case .notDetermined:
                    Button("Allow") {
                        Task {
                            _ = try? await UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound])
                            await refresh()
                        }
                    }
                    .buttonStyle(.kodosi(.secondary, size: .small))
                    .accessibilityIdentifier("settings.permissions.notifications")
                case .denied:
                    Button("Open System Settings") { Privacy.openNotifications() }
                        .buttonStyle(.kodosi(.secondary, size: .small))
                        .accessibilityIdentifier("settings.permissions.notifications")
                default:
                    EmptyView()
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
        accessibility = Privacy.accessibility
        async let notificationSettings = UNUserNotificationCenter.current().notificationSettings().authorizationStatus
        async let recording = Privacy.freshScreenRecording()
        notifications = await notificationSettings
        screenRecording = await recording
    }
}

struct FullDiskAccessRow: View {
    @Environment(\.theme) private var theme
    @State private var granted: Bool?

    var body: some View {
        ListRow(String(localized: "Full Disk Access"),
                subtitle: granted.map { $0 ? String(localized: "On") : String(localized: "Lets Kodosi copy sign-ins from Safari and other browsers") },
                symbol: .drive, tint: TileTint.graphite)
        {
            if granted == false {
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
    @State private var permission: AVAudioApplication.recordPermission?

    private var subtitle: String? {
        switch permission {
        case nil: nil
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
                Button("Open System Settings") { Privacy.open(.microphone) }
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
    let granted: Bool?

    var body: some View {
        ListRow(title, subtitle: granted.map { $0 ? String(localized: "On") : use }, symbol: symbol, tint: tint) {
            if granted == false {
                Button("Allow…") { PrivacyGuide.shared.show(pane, theme: theme) }
                    .buttonStyle(.kodosi(.secondary, size: .small))
                    .accessibilityIdentifier(identifier)
            }
        }
    }
}
