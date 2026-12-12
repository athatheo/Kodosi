import KodosiBridge
import KodosiDesign
import SwiftUI

struct Machine: Identifiable, Equatable {
    static let here = "here"

    let id: String
    let name: String
    let own: Bool
    let online: Bool
    let power: ComputerPower?

    var asleep: Bool {
        power?.away == .asleep
    }

    var symbol: KodosiIcon {
        own ? .computerMac : .computer(power?.system)
    }

    var tint: Color {
        own ? TileTint.orange : TileTint.graphite
    }
}

extension AppDependencies {
    var machines: [Machine] {
        let labels = deviceLabels
        let listed = power.computers(of: account).map { device in
            let own = device.deviceId == account.selfDeviceId
            let online = own || (account.online && account.onlineHosts.contains(device.deviceId))
            return Machine(id: device.deviceId, name: labels.device(device), own: own, online: online,
                           power: power.computers[device.deviceId])
        }
        if listed.contains(where: \.own) || power.keepsAwake == nil {
            return listed
        }
        return [Machine(id: Machine.here, name: String(localized: "This Mac"), own: true, online: true, power: nil)] + listed
    }
}

struct MachinesSheet: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.closePanel) private var dismiss
    @Environment(\.theme) private var theme

    var body: some View {
        let machines = deps.machines
        let shown = machines.first { $0.id == deps.workbench.shownMachine } ?? machines.first
        let listed = machines.count > 1
        VStack(spacing: 0) {
            HStack(spacing: 12) {
                Text("Machines").appTextStyle(.title).foregroundStyle(theme.colors.ink)
                Spacer()
                IconButton(title: "Close", symbol: .close, identifier: "panel.machines.close") { dismiss() }
                    .keyboardShortcut(.cancelAction)
            }
            .padding(.leading, 22).padding(.trailing, 14).frame(height: 60)
            HStack(alignment: .top, spacing: 0) {
                if listed {
                    MachineList(machines: machines, shown: shown?.id)
                }
                if let shown {
                    SteadyScrollView {
                        MachinePage(machine: shown).id(shown.id).padding(.horizontal, 22).padding(.bottom, 22)
                    }
                    .scrollBounceBehavior(.basedOnSize)
                    .frame(height: listed ? 600 : 540)
                }
            }
            .frame(height: listed ? 600 : 540, alignment: .top)
        }
        .frame(idealWidth: listed ? 760 : 520, maxWidth: listed ? 760 : 520)
        .onAppear {
            if deps.account.userId != nil {
                deps.perform("devices.refresh")
            }
        }
        .onChange(of: deps.accountEpoch) { _, _ in dismiss() }
    }
}

private struct MachineList: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    @Namespace private var pill
    let machines: [Machine]
    let shown: String?

    var body: some View {
        VStack(spacing: 2) {
            ForEach(machines) { machine in
                let selected = machine.id == shown
                Button {
                    deps.workbench.shownMachine = machine.id
                } label: {
                    HStack(spacing: 10) {
                        IconTile(symbol: machine.symbol, tint: machine.tint, size: 26)
                        Text(machine.name).appTextStyle(.body).fontWeight(.medium).lineLimit(1).truncationMode(.middle)
                            .foregroundStyle(machine.online ? theme.colors.ink : theme.colors.inkMuted)
                        Spacer(minLength: 6)
                        MachineSign(machine: machine)
                    }
                    .padding(.leading, 10).padding(.trailing, 12).frame(height: 44)
                    .background {
                        if selected {
                            SelectionPill(namespace: pill, radius: Radius.tile)
                        }
                    }
                    .hoverRow(radius: Radius.tile, selected: selected)
                }
                .buttonStyle(.plain)
                .accessibilityValue(Text(verbatim: machine.power?.busy?.label ?? machine.power?.kind ?? ""))
                .accessibilityAddTraits(selected ? .isSelected : [])
                .accessibilityIdentifier("panel.machines.machine.\(machine.id)")
            }
        }
        .padding(6)
        .frame(width: 228)
        .well(Radius.xl)
        .animation(theme.motion.snappy, value: shown)
        .padding(.leading, 14)
    }
}

private struct MachineSign: View {
    @Environment(\.theme) private var theme
    let machine: Machine

    var body: some View {
        if !machine.online {
            Image(icon: machine.asleep ? .asleep : .offline).font(scaled: 11, weight: .semibold)
                .foregroundStyle(theme.colors.inkFaint)
        }
    }
}

private struct MachinePage: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.closePanel) private var dismiss
    @Environment(\.theme) private var theme
    @State private var confirmingSleep = false
    @State private var confirmingTest = false
    let machine: Machine

    private var launcher: LauncherState {
        deps.launcher(for: machine.own ? nil : machine.id)
    }

    private var keepAwake: KeepAwake? {
        machine.own ? deps.power.keepsAwake : machine.power?.keepAwake
    }

    private var ready: ComputerPower? {
        deps.power.readyForSleep(machine.id, account: deps.account)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 18) {
            hero
            if let problem = machine.power?.problem {
                VStack(alignment: .leading, spacing: 8) {
                    ErrorNote(message: problem)
                    if machine.power?.localNetworkRefused == true {
                        Button("Open System Settings") { Privacy.open(.localNetwork) }
                            .buttonStyle(.kodosi(.secondary, size: .small))
                            .accessibilityIdentifier("panel.machines.localNetwork")
                    }
                }
                .transition(AnyTransition.rise)
            }
            let wakes = machine.power?.wakes
            if keepAwake != nil || wakes != nil {
                ListGroup {
                    if let keepAwake {
                        ListRow(String(localized: "Stay awake"),
                                subtitle: keepAwake == .always ? String(localized: "On battery, only while agents work.") : nil,
                                symbol: .awake, tint: TileTint.orange)
                        {
                            SegmentedPill(selection: Binding(get: { keepAwake }, set: keep), options: [
                                SegmentOption(value: KeepAwake.agents, title: String(localized: "While agents work")),
                                SegmentOption(value: KeepAwake.always, title: String(localized: "Always")),
                                SegmentOption(value: KeepAwake.never, title: String(localized: "Never")),
                            ], compact: true, identifier: "panel.machines.keepAwake")
                                .fixedSize()
                                .disabled(!machine.own && ready == nil)
                        }
                        .wholeSubtitle()
                    }
                    if let wakes {
                        WakeRow(wakes: wakes, note: machine.power?.note, check: ready?.canTest == true ? { confirmingTest = true } : nil)
                            .accessibilityIdentifier("panel.machines.wakes")
                    }
                }
            }
            if machine.online {
                MachineAgentsSection(launcher: launcher, runInSession: run)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .buttonStyle(.kodosi(.secondary))
        .animation(theme.motion.fade, value: machine.power?.problem != nil)
        .animation(theme.motion.fade, value: launcher.catalog)
        .task(id: "\(machine.id) \(machine.online)") {
            guard machine.online else { return }
            async let catalog: Void = launcher.refresh()
            async let updates: Void = launcher.checkUpdates()
            async let tasks: Void = launcher.watchTasks()
            _ = await (catalog, updates, tasks)
        }
        .onChange(of: ready) {
            confirmingSleep = false
            confirmingTest = false
        }
        .confirmationDialog("Put \(machine.name) to sleep?", isPresented: $confirmingSleep, titleVisibility: .visible) {
            Button("Sleep") {
                if let ready {
                    deps.power.sleep(ready)
                }
            }
            .accessibilityIdentifier("panel.machines.confirmSleep")
        } message: {
            Text(verbatim: [String(localized: "Its sessions pause until it wakes."), machine.power?.sleepWarning].compactMap(\.self)
                .joined(separator: "\n\n"))
        }
        .confirmationDialog("Check that \(machine.name) wakes from sleep?", isPresented: $confirmingTest, titleVisibility: .visible) {
            Button("Check") {
                if let ready {
                    deps.power.testWake(ready)
                }
            }
            .accessibilityIdentifier("panel.machines.confirmTestWake")
        } message: {
            Text("Kodosi puts it to sleep, then wakes it.")
        }
    }

    private func run(_ command: String) {
        dismiss()
        Task {
            do {
                try await deps.createSession(
                    directory: machine.own ? deps.settings.lastWorkingDir : nil, computer: machine.own ? nil : machine.id, command: command,
                )
            } catch RuntimeError.refused {
            } catch {
                deps.errorMessage = error.localizedDescription
            }
        }
    }

    private var hero: some View {
        HStack(spacing: 14) {
            IconTile(symbol: machine.symbol, tint: machine.tint, size: 44)
            VStack(alignment: .leading, spacing: 2) {
                Text(machine.name).appTextStyle(.title).foregroundStyle(theme.colors.ink).lineLimit(1).truncationMode(.middle)
                if !kind.isEmpty {
                    Text(verbatim: kind).appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
                }
            }
            Spacer(minLength: 12)
            powerKey
        }
    }

    private var kind: String {
        if machine.own {
            let here = String(localized: "This Mac")
            return machine.name == here ? "" : here
        }
        return machine.power?.kind ?? ""
    }

    @ContentBuilder
    private var powerKey: some View {
        if let busy = machine.power?.busy {
            HStack(spacing: 8) {
                BreathingDot(color: theme.colors.glowOrange)
                Text(verbatim: busy.label).appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
            }
            .accessibilityIdentifier("panel.machines.busy")
        } else if machine.power?.canWake == true {
            Button("Wake") { deps.power.wake(machine.id) }
                .buttonStyle(.kodosi(.primary))
                .accessibilityIdentifier("panel.machines.wake")
        } else if !machine.own, ready != nil {
            Button("Sleep…") { confirmingSleep = true }
                .accessibilityIdentifier("panel.machines.sleep")
        }
    }

    private func keep(_ choice: KeepAwake) {
        if machine.own {
            deps.power.keepAwake(choice)
        } else {
            deps.power.keepAwake(choice, on: machine.id)
        }
    }
}
