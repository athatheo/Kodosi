import KodosiBridge
import KodosiDesign
import SwiftUI

struct AgentMenuSection: View {
    @Environment(AppModel.self) private var model
    let session: RuntimeSession
    let live: AgentLive
    var nested = false

    private var agent: AgentKind {
        AgentKind(program: session.program)
    }

    private var settings: AgentSettings {
        session.programSettings ?? AgentSettings()
    }

    private var pending: AgentSettings {
        session.programPending ?? AgentSettings()
    }

    private var launcher: LauncherState? {
        guard session.isOwner, let host = session.hostDeviceId else { return nil }
        return model.launcher(for: host)
    }

    private var models: AgentModels? {
        launcher?.models[agent.rawValue]
    }

    private var current: AgentSettings {
        settings.applying(pending)
    }

    private var currentModel: String? {
        current.model
    }

    private var currentEffort: String? {
        current.effort
    }

    private var currentPermissions: AgentPermissions? {
        current.permissions
    }

    private var currentFast: Bool {
        current.fast ?? false
    }

    private var modelChoices: [AgentModel] {
        live.model ? models?.models ?? [] : []
    }

    private var effortLevels: [AgentOption] {
        live.effort ? models?.efforts(for: currentModel) ?? [] : []
    }

    private var contexts: [ModelContext] {
        models?.contexts(for: currentModel) ?? []
    }

    private var currentWindow: ModelContext? {
        contexts.first { $0.id == current.context }
    }

    var body: some View {
        if shows {
            if nested {
                Menu {
                    rows
                } label: {
                    Label(agent.label, icon: .agent)
                    if !summary.isEmpty {
                        Text(verbatim: summary)
                    }
                }
                .accessibilityIdentifier("terminal.menu.agent")
            } else {
                Section(agent.label) {
                    rows
                }
            }
        }
    }

    @ContentBuilder
    private var rows: some View {
        if live.model, models == nil, let launcher {
            Button {
                Task { await launcher.loadModels(agent.rawValue, ask: true) }
            } label: {
                Label("Load models", icon: .agent)
            }
            .disabled(launcher.loadingModels.contains(agent.rawValue))
            .accessibilityIdentifier("terminal.menu.models")
        }
        if !modelChoices.isEmpty {
            Picker(selection: choice(currentModel ?? "") { AgentSettings(model: $0) }) {
                ForEach(modelChoices) { option in
                    Text(verbatim: option.label).tag(option.id)
                }
            } label: {
                Label("Model", icon: .agent)
                Text(verbatim: shown(modelLabel, waits: pending.model != nil))
            }
            .pickerStyle(.menu)
            .accessibilityIdentifier("terminal.menu.model")
        }
        if !effortLevels.isEmpty {
            Picker(selection: choice(currentEffort ?? "") { AgentSettings(effort: $0) }) {
                ForEach(effortLevels) { level in
                    Text(verbatim: level.label).tag(level.id)
                }
            } label: {
                Label("Effort", icon: .gauge)
                Text(verbatim: shown(effortLabel ?? "", waits: pending.effort != nil))
            }
            .pickerStyle(.menu)
            .accessibilityIdentifier("terminal.menu.effort")
        }
        if live.context, contexts.count > 1 {
            Picker(selection: choice(current.context ?? "") { AgentSettings(context: $0) }) {
                ForEach(contexts) { context in
                    Text(verbatim: context.label).tag(context.id)
                }
            } label: {
                Label("Context window", icon: .chip)
                Text(verbatim: shown(currentWindow?.label ?? "", waits: pending.context != nil))
            }
            .pickerStyle(.menu)
            .accessibilityIdentifier("terminal.menu.context")
            if currentWindow?.costsMore == true {
                Text("Costs more with this model.")
            }
        }
        if live.fast {
            Toggle(isOn: choice(currentFast) { AgentSettings(fast: $0) }) {
                Label(shown(String(localized: "Fast mode"), waits: pending.fast != nil), icon: .bolt)
            }
            .accessibilityIdentifier("terminal.menu.fast")
        }
        if !live.permissions.isEmpty {
            let options = AgentPermissions.allCases.filter { live.permissions.contains($0) || $0 == currentPermissions }
            Picker(selection: choice(currentPermissions?.rawValue ?? "") { AgentSettings(permissions: AgentPermissions(rawValue: $0)) }) {
                ForEach(options, id: \.self) { option in
                    Text(verbatim: option.label).tag(option.rawValue)
                }
            } label: {
                Label("Permissions", icon: (currentPermissions ?? .ask).symbol)
                Text(verbatim: shown(currentPermissions?.label ?? "", waits: pending.permissions != nil))
            }
            .pickerStyle(.menu)
            .accessibilityIdentifier("terminal.menu.permissions")
        }
        if live.keeps {
            Text("\(agent.label) also keeps the model, effort and fast mode the next time it starts.")
        }
    }

    private var shows: Bool {
        session.canControl && ((launcher != nil && (live.model || live.effort || live.context)) || live.fast || !live.permissions.isEmpty)
    }

    private var summary: String {
        var values: [String] = []
        if !modelChoices.isEmpty {
            values.append(modelLabel)
            if let currentWindow {
                values.append(currentWindow.label)
            }
        }
        if !effortLevels.isEmpty, let effortLabel {
            values.append(effortLabel)
        }
        if !live.permissions.isEmpty, let currentPermissions {
            values.append(currentPermissions.label)
        }
        return values.joined(separator: " · ")
    }

    private var effortLabel: String? {
        effortLevels.first { $0.id == currentEffort }?.label
    }

    private var modelLabel: String {
        guard let currentModel else { return String(localized: "Default") }
        return models?.models.first { $0.id == currentModel }?.label ?? currentModel
    }

    private func shown(_ value: String, waits: Bool) -> String {
        waits ? String(localized: "\(value), after this turn") : value
    }

    private func choice<Value: Equatable & Sendable>(_ current: Value, change: @escaping (Value) -> AgentSettings) -> Binding<Value> {
        Binding(get: { current }, set: { picked in
            if picked != current {
                model.sessions.changeAgent(change(picked), in: session)
            }
        })
    }
}

extension View {
    func loadsAgentModels(of session: RuntimeSession) -> some View {
        modifier(AgentModelsLoader(session: session))
    }
}

private struct AgentModelsLoader: ViewModifier {
    @Environment(AppModel.self) private var model
    let session: RuntimeSession

    func body(content: Content) -> some View {
        content.task(id: session.program) {
            guard session.isOwner, session.canControl, let host = session.hostDeviceId else { return }
            let launcher = model.launcher(for: host)
            await launcher.refresh()
            await launcher.loadModels(AgentKind(program: session.program).rawValue)
        }
    }
}
