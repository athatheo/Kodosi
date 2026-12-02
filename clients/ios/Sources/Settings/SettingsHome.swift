import KodosiBridge
import KodosiDesign
import SwiftUI

struct SettingsHome: View {
    @Environment(AppModel.self) private var model
    @Environment(\.theme) private var theme
    @Environment(\.wideLayout) private var wide
    @AppStorage(BarLayout.storageKey) private var bar = BarLayout()

    private var account: AccountStore {
        model.account
    }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 22) {
                AccountHeader()
                if wide {
                    NotesSection()
                } else if bar.endsWithSettings {
                    RestPlaces()
                }
                FriendsSection()
                DevicesSection()
                if account.localDeviceEnrolled {
                    RecoverySection()
                }
                TerminalSection()
                AgentsSection()
                DocumentsSection()
                NotificationsSection()
                PrivacySection()
                if !wide {
                    BarSection()
                }
                LanguageSection()
                AboutSection()
                AccountDeletion()
                KodosiWordmark(size: 15)
                    .frame(maxWidth: .infinity)
                    .padding(.vertical, 8)
            }
            .settingsPage()
        }
        .background(theme.colors.surface)
        .tabPage("Settings")
        .navigationDestination(for: PeopleRoute.self) { _ in PeopleHome() }
        .navigationDestination(for: FriendRoute.self) { FriendDetailView(userId: $0.userId) }
        .navigationDestination(for: ComputerRoute.self) { ComputerDetailView(deviceId: $0.deviceId) }
        .navigationDestination(for: SessionRoute.self) { SessionScreen(sessionId: $0.sessionId) }
        .navigationDestination(for: ProjectRoute.self) { ProjectScreen(projectId: $0.projectId) }
        .animation(theme.motion.spring, value: account.devices)
        .animation(theme.motion.spring, value: account.deviceRequests)
        .animation(theme.motion.spring, value: account.pendingReset)
        .animation(theme.motion.spring, value: account.deletion)
        .animation(theme.motion.snappy, value: account.creatingRecoveryKey)
        .refreshable { await account.refreshDevices() }
        .task { await account.refreshDevices() }
        .task(id: account.computers.map(\.deviceId)) { await model.refreshLaunchers() }
    }
}

extension View {
    func settingsPage() -> some View {
        padding(.horizontal, 16)
            .padding(.top, 8)
            .padding(.bottom, 28)
            .frame(maxWidth: 760)
            .frame(maxWidth: .infinity)
    }
}
