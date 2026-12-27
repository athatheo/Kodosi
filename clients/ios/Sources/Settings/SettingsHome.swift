import KodosiBridge
import KodosiDesign
import SwiftUI

struct SettingsHome: View {
    @Environment(AppModel.self) private var model
    @Environment(\.theme) private var theme
    @Environment(\.wideLayout) private var wide
    @AppStorage(BarLayout.storageKey) private var bar = BarLayout()
    @State private var showsDeletionPage = false
    @State private var showsDosiSettings = false

    private var account: AccountStore {
        model.account
    }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 22) {
                AccountCard()
                if !wide, bar.endsWithSettings {
                    RestPlaces()
                }
                FriendsSection()
                DevicesSection()
                if account.isReady {
                    RecoveryKeyCard()
                }
                TerminalSection()
                AgentsSection()
                DosiSetting(model.dosi) {
                    Button { showsDosiSettings = true } label: {
                        ListRow(String(localized: "Dosi settings"), symbol: .settings, tint: TileTint.graphite) {
                            Disclosure()
                        }
                    }
                    .buttonStyle(ListRowButtonStyle())
                    .accessibilityIdentifier("settings.dosi.open")
                }
                if account.isReady { SpeechSettings(symbol: .mic).id(account.userId) }
                VStack(alignment: .leading, spacing: 8) {
                    ListHeader(title: "Documents").padding(.leading, 4)
                    DocumentSettings()
                }
                NotificationsSection()
                PrivacySection()
                if !wide {
                    BarSection()
                }
                LanguageSection()
                AboutSection()
                AccountDeletion { _ in showsDeletionPage = true }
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
        .sheet(isPresented: Binding { account.newRecoveryKey != nil } set: { if !$0 { account.dismissRecoveryKey() } }) {
            RecoveryKeySheet(key: account.newRecoveryKey ?? "") { account.dismissRecoveryKey() }
        }
        .sheet(isPresented: $showsDeletionPage) {
            if let page = account.deletionPage {
                SafariView(url: page).ignoresSafeArea()
            }
        }
        .sheet(isPresented: $showsDosiSettings) { DosiSettingsSheet() }
        .onChange(of: account.deletionPage) { _, page in showsDeletionPage = page != nil }
        .task(id: model.power.startable.map(\.deviceId)) { await lookAtAgents() }
        .refreshable { await account.refreshDevices() }
    }

    private func lookAtAgents() async {
        let launchers = model.power.startable.map { model.launcher(for: $0.deviceId) }
        await withDiscardingTaskGroup { group in
            for launcher in launchers {
                group.addTask { await launcher.look() }
            }
        }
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
