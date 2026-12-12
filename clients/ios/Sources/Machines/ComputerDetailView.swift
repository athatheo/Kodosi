import KodosiBridge
import KodosiDesign
import SwiftUI

struct ComputerRoute: Hashable {
    let deviceId: String
}

struct ComputerDetailView: View {
    @Environment(AppModel.self) private var model
    @Environment(\.theme) private var theme
    @Environment(\.dismiss) private var dismiss
    @Environment(\.openRoute) private var openRoute
    @State private var started: String?
    @State private var confirmingSleep = false
    @State private var confirmingTest = false
    @State private var confirmingRemoval = false
    let deviceId: String

    private var account: AccountStore {
        model.account
    }

    private var device: MyDeviceEntry? {
        account.devices.first { $0.deviceId == deviceId }
    }

    private var power: ComputerPower? {
        model.power.computers[deviceId]
    }

    private var ready: ComputerPower? {
        model.power.readyForSleep(deviceId, account: account)
    }

    var body: some View {
        Group {
            if let device {
                page(device)
            } else {
                theme.colors.surface
            }
        }
        .onChange(of: device == nil, initial: true) { _, gone in
            if gone {
                dismiss()
            }
        }
        .onChange(of: started.flatMap { model.sessions.session($0) } != nil) { openStarted() }
    }

    private func run(_ command: String) {
        Task {
            do {
                started = try await model.sessions.start(SessionStart(computer: deviceId, command: command))
            } catch {
                model.notices.show(error)
            }
        }
    }

    private func openStarted() {
        guard let started, model.sessions.session(started) != nil else { return }
        self.started = nil
        openRoute(SessionRoute(sessionId: started))
    }

    private func page(_ device: MyDeviceEntry) -> some View {
        let online = account.online && account.onlineHosts.contains(deviceId)
        let launcher = model.launcher(for: deviceId)
        return ScrollView {
            VStack(alignment: .leading, spacing: 22) {
                hero(device, online: online)
                if let problem = power?.problem {
                    ErrorNote(message: problem).transition(AnyTransition.rise)
                }
                if let power {
                    ListGroup(title: "Stay awake", footer: power.keepAwake == .always ? "On battery, only while agents work." : nil) {
                        ForEach(KeepAwake.allCases, id: \.self) { choice in
                            Button {
                                if choice != power.keepAwake {
                                    model.power.keepAwake(choice, on: deviceId)
                                }
                            } label: {
                                ListRow(title(choice), symbol: symbol(choice), tint: tint(choice)) {
                                    if choice == power.keepAwake {
                                        Image(icon: .check).font(scaled: 14, weight: .semibold).foregroundStyle(theme.colors.accentStrong)
                                            .transition(AnyTransition.pop)
                                    }
                                }
                            }
                            .buttonStyle(ListRowButtonStyle())
                            .disabled(ready == nil)
                            .accessibilityAddTraits(choice == power.keepAwake ? .isSelected : [])
                            .accessibilityIdentifier("computer.keepAwake.\(choice.rawValue)")
                        }
                    }
                }
                if let wakes = power?.wakes {
                    ListGroup {
                        WakeRow(wakes: wakes, note: power?.note, check: ready?.canTest == true ? { confirmingTest = true } : nil)
                            .accessibilityIdentifier("computer.wakes")
                            .confirmationDialog(Text("Check that \(device.title) wakes from sleep?"), isPresented: $confirmingTest,
                                                titleVisibility: .visible)
                            {
                                Button("Check") {
                                    if let ready {
                                        model.power.testWake(ready)
                                    }
                                }
                                .accessibilityIdentifier("computer.confirmTestWake")
                            } message: {
                                Text("Kodosi puts it to sleep, then wakes it.")
                            }
                    }
                }
                if online {
                    MachineAgentsSection(launcher: launcher, runInSession: run)
                }
                if account.canRemove(device) {
                    ListGroup {
                        Button { confirmingRemoval = true } label: {
                            ListRow(String(localized: "Remove…"), symbol: .minusCircle, tint: TileTint.red, titleColor: theme.colors.danger)
                        }
                        .buttonStyle(ListRowButtonStyle())
                        .accessibilityIdentifier("computer.remove")
                        .confirmationDialog(Text("Remove \(device.title)?"), isPresented: $confirmingRemoval, titleVisibility: .visible) {
                            Button("Remove", role: .destructive) { account.revokeDevice(device) }
                                .accessibilityIdentifier("computer.confirmRemove")
                        } message: {
                            Text(device.removalMessage(hasRecoveryKey: account.hasRecoveryKey))
                        }
                    }
                }
            }
            .settingsPage()
        }
        .background(theme.colors.surface)
        .navigationTitle(device.title)
        .navigationBarTitleDisplayMode(.inline)
        .onChange(of: ready) {
            confirmingSleep = false
            confirmingTest = false
        }
        .task(id: "\(deviceId) \(online)") {
            guard online else { return }
            async let catalog: Void = launcher.refresh()
            async let updates: Void = launcher.checkUpdates()
            async let tasks: Void = launcher.watchTasks()
            _ = await (catalog, updates, tasks)
        }
    }

    private func hero(_ device: MyDeviceEntry, online: Bool) -> some View {
        let kind = power?.kind ?? (online ? "" : String(localized: "Offline"))
        return VStack(spacing: 8) {
            IconTile(symbol: .computer(power?.system), tint: TileTint.graphite, size: 56)
            Text(device.title).appTextStyle(.title).foregroundStyle(theme.colors.ink).multilineTextAlignment(.center)
            if !kind.isEmpty {
                Text(kind).appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
                    .accessibilityIdentifier("computer.status")
            }
            if let busy = power?.busy {
                Text(verbatim: busy.label).appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
                    .accessibilityIdentifier("computer.busy")
            } else if power?.canWake == true {
                Button("Wake") { model.power.wake(deviceId) }
                    .buttonStyle(.kodosi(.primary))
                    .padding(.top, 4)
                    .accessibilityIdentifier("computer.wake")
            } else if let ready {
                Button("Sleep…") { confirmingSleep = true }
                    .buttonStyle(.kodosi(.secondary))
                    .padding(.top, 4)
                    .accessibilityIdentifier("computer.sleep")
                    .confirmationDialog(Text("Put \(device.title) to sleep?"), isPresented: $confirmingSleep, titleVisibility: .visible) {
                        Button("Sleep") { model.power.sleep(ready) }
                            .accessibilityIdentifier("computer.confirmSleep")
                    } message: {
                        Text(verbatim: [String(localized: "Its sessions pause until it wakes."), ready.sleepWarning].compactMap(\.self)
                            .joined(separator: "\n\n"))
                    }
            }
        }
        .frame(maxWidth: .infinity)
        .padding(.top, 8)
    }

    private func title(_ choice: KeepAwake) -> String {
        switch choice {
        case .agents: String(localized: "While agents work")
        case .always: String(localized: "Always")
        case .never: String(localized: "Never")
        }
    }

    private func symbol(_ choice: KeepAwake) -> KodosiIcon {
        switch choice {
        case .agents: .agents
        case .always: .awake
        case .never: .asleep
        }
    }

    private func tint(_ choice: KeepAwake) -> Color {
        switch choice {
        case .agents: TileTint.blue
        case .always: TileTint.orange
        case .never: TileTint.purple
        }
    }
}
