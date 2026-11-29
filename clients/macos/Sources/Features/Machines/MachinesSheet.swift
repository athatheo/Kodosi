import KodosiBridge
import KodosiDesign
import SwiftUI

/// One computer of the person, as the sheet of the person's computers shows it.
struct Machine: Identifiable, Equatable {
    /// The id of this Mac while no account knows it.
    static let here = "here"

    let id: String
    let name: String
    let own: Bool
    let online: Bool
    let device: MyDeviceEntry?
    let power: ComputerPower?

    var asleep: Bool {
        !online && power?.asleep == true
    }

    var symbol: String {
        DeviceGlyph.symbol(for: name)
    }

    var tint: Color {
        own ? TileTint.orange : TileTint.graphite
    }
}

extension AppDependencies {
    var machines: [Machine] {
        let listed = power.computers(of: account).map { device in
            let own = device.deviceId == account.selfDeviceId
            return Machine(id: device.deviceId, name: device.label, own: own, online: own || account.onlineHosts.contains(device.deviceId),
                           device: device, power: power.computers[device.deviceId])
        }
        if listed.contains(where: \.own) || power.keepsAwake == nil {
            return listed
        }
        return [Machine(id: Machine.here, name: String(localized: "This Mac"), own: true, online: true, device: nil, power: nil)] + listed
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
                Text("My machines").appTextStyle(.title).foregroundStyle(theme.colors.ink)
                Spacer()
                IconButton(title: "Close", symbol: "xmark", identifier: "panel.machines.close") { dismiss() }
                    .keyboardShortcut(.cancelAction)
            }
            .padding(.leading, 22).padding(.trailing, 14).frame(height: 60)
            HStack(alignment: .top, spacing: 0) {
                if listed {
                    MachineList(machines: machines, shown: shown?.id)
                }
                if let shown {
                    MachinePage(machine: shown).padding(.horizontal, 22)
                }
            }
            .padding(.bottom, 22)
            // The pages of the computers differ in height; the sheet keeps one height for most of them.
            .frame(minHeight: listed ? 300 : nil, alignment: .top)
        }
        .frame(idealWidth: listed ? 760 : 520, maxWidth: listed ? 760 : 520)
        .animation(theme.motion.spring, value: machines)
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
                    withAnimation(theme.motion.snappy) { deps.workbench.shownMachine = machine.id }
                } label: {
                    HStack(spacing: 10) {
                        IconTile(symbol: machine.symbol, tint: machine.tint, size: 26)
                        Text(machine.name).appTextStyle(.body).fontWeight(.medium).lineLimit(1)
                            .foregroundStyle(machine.online ? theme.colors.ink : theme.colors.inkMuted)
                        Spacer(minLength: 6)
                        MachineSign(machine: machine)
                    }
                    .padding(.leading, 10).padding(.trailing, 12).frame(height: 44)
                    .background {
                        if selected {
                            SelectionPill(namespace: pill, radius: Radius.lg)
                        }
                    }
                    .hoverRow(radius: Radius.lg, selected: selected)
                }
                .buttonStyle(.plain)
                .accessibilityValue(Text(verbatim: machine.power?.kind(online: machine.online) ?? ""))
                .accessibilityAddTraits(selected ? .isSelected : [])
                .accessibilityIdentifier("panel.machines.machine.\(machine.id)")
            }
        }
        .padding(6)
        .frame(width: 228)
        .well(Radius.xl)
        .padding(.leading, 14)
    }
}

/// What a computer does when it is not simply on: it sleeps, it wakes, or nothing reaches it.
private struct MachineSign: View {
    @Environment(\.theme) private var theme
    let machine: Machine

    var body: some View {
        if machine.power?.busy == .waking {
            BreathingDot(color: theme.colors.glowOrange).accessibilityLabel(Text("Waking…"))
        } else if !machine.online {
            Image(systemName: machine.asleep ? "moon.zzz.fill" : "wifi.slash").font(scaled: 11, weight: .semibold)
                .foregroundStyle(theme.colors.inkFaint).accessibilityHidden(true)
        }
    }
}

private struct MachinePage: View {
    @Environment(AppDependencies.self) private var deps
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

    private var settles: Bool {
        machine.online && machine.power?.busy == nil
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 18) {
            hero
            if let problem = machine.power?.problem {
                ErrorNote(message: problem).transition(AnyTransition.rise)
            }
            if let keepAwake {
                ListGroup(footer: settles ? awakeFooter(keepAwake) : "You can change this while it is online.") {
                    ListRow(String(localized: "Stay awake"), symbol: "sun.max", tint: TileTint.orange) {
                        SegmentedPill(selection: Binding(get: { keepAwake }, set: keep), options: [
                            SegmentOption(value: KeepAwake.agents, title: String(localized: "While agents work")),
                            SegmentOption(value: KeepAwake.always, title: String(localized: "Always")),
                            SegmentOption(value: KeepAwake.never, title: String(localized: "Never")),
                        ], compact: true, identifier: "panel.machines.keepAwake")
                            .disabled(!settles)
                    }
                }
            }
            let agents = machine.online ? launcher.installed : []
            if machine.power?.note != nil || !agents.isEmpty {
                ListGroup {
                    if let note = machine.power?.note {
                        WakeLine(note: note, wakes: machine.power?.wakes) {
                            if machine.power?.canTest == true {
                                Button("Test wake…") { confirmingTest = true }
                                    .buttonStyle(.kodosi(.secondary, size: .small))
                                    .accessibilityIdentifier("panel.machines.testWake")
                            }
                        }
                    }
                    if !agents.isEmpty {
                        ListRow(String(localized: "Agents"), symbol: "sparkle", tint: TileTint.blue) {
                            HStack(spacing: 6) {
                                ForEach(agents) { agent in
                                    AgentMark(kind: agent.kind, size: 24).tip(verbatim: agent.kind.label)
                                        .accessibilityLabel(Text(verbatim: agent.kind.label))
                                }
                            }
                        }
                    }
                }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .buttonStyle(.kodosi(.secondary))
        .animation(theme.motion.spring, value: machine)
        .animation(theme.motion.spring, value: launcher.catalog)
        .task(id: "\(machine.id) \(machine.online)") {
            if machine.online {
                await launcher.refresh()
            }
        }
        .confirmationDialog("Put \(machine.name) to sleep?", isPresented: $confirmingSleep, titleVisibility: .visible) {
            Button("Sleep") {
                if let device = machine.device {
                    deps.power.sleep(device)
                }
            }
            .accessibilityIdentifier("panel.machines.confirmSleep")
        } message: {
            Text(verbatim: [String(localized: "Its terminals pause until it wakes."), machine.power?.sleepWarning].compactMap(\.self)
                .joined(separator: "\n\n"))
        }
        .confirmationDialog("Test the wake of \(machine.name)?", isPresented: $confirmingTest, titleVisibility: .visible) {
            Button("Test") {
                if let device = machine.device {
                    deps.power.testWake(device)
                }
            }
            .accessibilityIdentifier("panel.machines.confirmTestWake")
        } message: {
            Text("Kodosi puts it to sleep and wakes it again. Its terminals pause for about a minute. If it does not wake, wake it by hand.")
        }
    }

    private var hero: some View {
        HStack(spacing: 14) {
            IconTile(symbol: machine.symbol, tint: machine.tint, size: 44)
            VStack(alignment: .leading, spacing: 2) {
                Text(machine.name).appTextStyle(.title).foregroundStyle(theme.colors.ink).lineLimit(1)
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
            // While no account names this Mac, "This Mac" is already its name.
            return machine.device == nil ? "" : String(localized: "This Mac")
        }
        return machine.power?.kind(online: machine.online) ?? ""
    }

    @ContentBuilder
    private var powerKey: some View {
        if let busy = machine.power?.busy {
            HStack(spacing: 8) {
                BreathingDot(color: theme.colors.glowOrange)
                Text(busy == .waking ? "Waking…" : "Testing…").appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
            }
            .accessibilityIdentifier("panel.machines.busy")
        } else if machine.power?.canWake == true {
            Button("Wake") { deps.power.wake(machine.id) }
                .buttonStyle(.kodosi(.primary))
                .accessibilityIdentifier("panel.machines.wake")
        } else if machine.online, !machine.own, machine.device != nil {
            Button("Sleep…") { confirmingSleep = true }
                .accessibilityIdentifier("panel.machines.sleep")
        }
    }

    private func awakeFooter(_ choice: KeepAwake) -> LocalizedStringKey {
        if machine.own {
            return switch choice {
            case .agents:
                "This Mac does not go to sleep by itself while an agent works, or for a few minutes after. An agent that waits for you does not keep it awake."
            case .always: "This Mac does not go to sleep by itself while Kodosi runs. On battery, it stays awake only while agents work."
            case .never: "This Mac can go to sleep while an agent works. The agent then pauses until the Mac wakes."
            }
        }
        return switch choice {
        case .agents:
            "\(machine.name) does not go to sleep by itself while an agent works, or for a few minutes after. An agent that waits for you does not keep it awake."
        case .always: "\(machine.name) does not go to sleep by itself while Kodosi runs. On battery, it stays awake only while agents work."
        case .never: "\(machine.name) can go to sleep while an agent works. The agent then pauses until it wakes."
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
