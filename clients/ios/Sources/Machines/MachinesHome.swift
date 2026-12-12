import KodosiBridge
import KodosiDesign
import SwiftUI

struct MachinesHome: View {
    @Environment(AppModel.self) private var model
    @Environment(\.theme) private var theme

    var body: some View {
        let computers = model.power.computers(of: model.account)
        Group {
            if computers.count == 1, let only = computers.first {
                ComputerDetailView(deviceId: only.deviceId).id(only.deviceId)
            } else {
                list(computers)
            }
        }
        .navigationDestination(for: ComputerRoute.self) { ComputerDetailView(deviceId: $0.deviceId) }
        .navigationDestination(for: SessionRoute.self) { SessionScreen(sessionId: $0.sessionId) }
        .task { await model.account.refreshDevices() }
        .accessibilityIdentifier("machines.home")
    }

    private func list(_ computers: [MyDeviceEntry]) -> some View {
        ScrollView {
            ListGroup {
                ForEach(computers) { computer in
                    MachineRow(computer: computer)
                }
            }
            .settingsPage()
            .opacity(computers.isEmpty ? 0 : 1)
            .animation(theme.motion.spring, value: computers)
        }
        .background(theme.colors.surface)
        .refreshable { await model.account.refreshDevices() }
        .overlay {
            if computers.isEmpty {
                EmptyState(title: "No computer is online", message: "Open Kodosi on one of your computers.") {
                    IconTile(symbol: .machines, tint: TileTint.graphite, size: 56)
                } actions: {
                    EmptyView()
                }
                .accessibilityIdentifier("machines.empty")
            }
        }
        .tabPage("Machines")
    }
}

private struct MachineRow: View {
    @Environment(AppModel.self) private var model
    @Environment(\.theme) private var theme
    let computer: MyDeviceEntry

    var body: some View {
        let power = model.power.computers[computer.deviceId]
        NavigationLink(value: ComputerRoute(deviceId: computer.deviceId)) {
            ListRow(computer.title, subtitle: power?.kind, symbol: .computer(power?.system), tint: TileTint.graphite) {
                if let busy = power?.busy {
                    Text(verbatim: busy.label).appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
                } else if power?.canWake == true {
                    Button("Wake") { model.power.wake(computer.deviceId) }
                        .buttonStyle(.kodosi(.secondary, size: .small))
                        .accessibilityLabel(Text("Wake \(computer.title)"))
                        .accessibilityIdentifier("machines.wake.\(computer.deviceId)")
                }
                Disclosure()
            }
        }
        .buttonStyle(ListRowButtonStyle())
        .accessibilityIdentifier("machines.open.\(computer.deviceId)")
    }
}
