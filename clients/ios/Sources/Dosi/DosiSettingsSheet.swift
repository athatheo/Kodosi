import KodosiBridge
import KodosiDesign
import SwiftUI

struct DosiSettingsSheet: View {
    @Environment(AppModel.self) private var model
    @Environment(\.theme) private var theme

    var body: some View {
        let computer = model.dosiComputer.flatMap { model.trustedDosiComputer($0.device) }
        let choosesComputer = model.dosiComputers.count > (computer == nil ? 0 : 1)
        VStack(alignment: .leading, spacing: 12) {
            if choosesComputer {
                DosiComputerMenu(computer: computer)
                    .disabled(model.dosiTalk.phase != .off || model.dosi.sending)
            }
            if let computer {
                if !model.account.online || model.dosiAway(computer) {
                    Label("\(computer.name) is offline", icon: .offline)
                        .appTextStyle(.callout).foregroundStyle(theme.colors.inkMuted)
                } else {
                    if !choosesComputer {
                        Label(computer.name, icon: .computer(model.power.system(of: computer.device)))
                            .appTextStyle(.callout).foregroundStyle(theme.colors.inkMuted)
                    }
                    let launcher = model.launcher(for: computer.device)
                    DosiPreferences(computer: computer, launcher: launcher).id(ObjectIdentifier(launcher))
                }
            } else if !choosesComputer {
                Label("Turn on Dosi in Kodosi Settings on one of your computers.", icon: .machines)
                    .appTextStyle(.callout).foregroundStyle(theme.colors.inkMuted)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .sheetPage(Text("Dosi settings"), width: 520, detents: [.medium, .large], leave: .close("dosi.settings.close"))
    }
}

private struct DosiPreferences: View {
    @Environment(AppModel.self) private var model
    @Environment(\.theme) private var theme
    let computer: DosiComputer
    let launcher: LauncherState
    @State private var setting = Attempt()

    var body: some View {
        let agents = launcher.installed.filter(\.dosi)
        VStack(alignment: .leading, spacing: 12) {
            if let choice = launcher.dosi, let agent = agents.first(where: { $0.agent == choice.agent }) ?? agents.first {
                ListGroup(footer: "Dosi uses these from your next message.") {
                    ChoiceRow(
                        title: String(localized: "Agent"), value: agent.kind.label, values: agents.map(\.agent), selection: agent.agent,
                        label: { AgentKind(program: $0).label }, choose: { setup(.tab($0)) },
                        leading: { AgentMark(kind: agent.kind, size: 28, activity: .awake) },
                    )
                    .accessibilityIdentifier("settings.dosi.agent")
                    picks(agent, choice.pick(agent.agent))
                }
                .disabled(setting.running)
            } else if launcher.dosi != nil {
                Text("No agents on this computer support Dosi.")
                    .appTextStyle(.callout).foregroundStyle(theme.colors.inkMuted)
            }
            if let failure = setting.failure {
                ErrorNote(message: failure)
            } else if let failure = launcher.failure {
                ErrorNote(message: failure)
                Button("Try again") { launcher.lookAgain() }
                    .buttonStyle(.kodosi(.secondary, size: .small))
            } else if setting.running || launcher.dosi == nil {
                ProgressView().frame(maxWidth: .infinity)
            }
        }
        .task { await launcher.look(dosi: true) }
    }

    @ContentBuilder private func picks(_ agent: AgentInfo, _ pick: AgentPick) -> some View {
        let accounts = agent.accounts.map(\.name).filter { $0 != "default" }
        if !accounts.isEmpty || pick.account != nil {
            let label = { (name: String?) in
                agent.accounts.first { $0.name == name }?.title ?? name ?? String(localized: "Default")
            }
            ChoiceRow(
                title: String(localized: "Account"), value: label(pick.account), values: [nil] + accounts,
                selection: pick.account, label: label, choose: { name in
                    var next = pick
                    next.account = name
                    setup(.pick(next))
                },
                leading: { IconTile(symbol: .person, tint: agent.kind.tint, size: 28) },
            )
            .accessibilityIdentifier("settings.dosi.account")
        }
        ModelRows(
            agent: agent.kind, models: agent.models?.models, loading: agent.modelsPending, model: pick.model,
            listsModels: agent.models?.models.isEmpty != true, efforts: agent.models?.efforts(for: pick.model) ?? [],
            effort: pick.effort, contexts: [], context: nil, auto: true, identifier: "settings.dosi",
            askModels: { await launcher.askModels(agent.agent) },
        ) { change in
            var next = pick
            switch change {
            case let .model(model): next.model = model
            case let .effort(effort): next.effort = effort
            case .context: return
            }
            setup(.pick(next))
        }
    }

    private func setup(_ change: AgentChoiceChange) {
        let epoch = model.accountEpoch
        setting.run {
            guard epoch == model.accountEpoch, model.dosiComputer?.device == computer.device,
                  model.trustedDosiComputer(computer.device) != nil else { return }
            try await model.dosi.choose(change, on: computer)
        }
    }
}
