import KodosiBridge
import KodosiDesign
import SwiftUI

struct AgentActions: View {
    enum Flyout {
        case model, permissions, output
    }

    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    @Environment(\.closePanel) private var close
    let session: RuntimeSession
    let agent: AgentKind
    let live: AgentLive
    let stageId: String
    @Binding var flyout: Flyout?
    var inSessionMenu = false

    private var settings: AgentSettings {
        session.programSettings ?? AgentSettings()
    }

    private var pending: AgentSettings {
        session.programPending ?? AgentSettings()
    }

    private var current: AgentSettings {
        settings.applying(pending)
    }

    private var launcher: LauncherState? {
        if session.kind == .local {
            return deps.launcher
        }
        guard session.isOwner, let host = session.hostDeviceId else { return nil }
        return deps.launcher(for: host)
    }

    private var models: AgentModels? {
        launcher?.models[agent.rawValue]
    }

    private var changesModel: Bool {
        (live.model || live.effort || live.context) && launcher != nil
    }

    private var model: String? {
        current.model
    }

    private var effort: String? {
        current.effort
    }

    private var context: String? {
        current.context
    }

    private var contexts: [ModelContext] {
        models?.contexts(for: model) ?? []
    }

    private var fast: Bool {
        current.fast ?? false
    }

    private var permissions: AgentPermissions? {
        current.permissions
    }

    private var output: AgentOutput? {
        settings.output
    }

    var body: some View {
        let showModel = !inSessionMenu && changesModel
        let showFast = !inSessionMenu && live.fast
        let shownOutput = inSessionMenu ? nil : output
        if showModel || showFast || !live.permissions.isEmpty || shownOutput != nil {
            PanelMenuHeader(verbatim: agent.label)
                .task {
                    if showModel {
                        await launcher?.loadModels(agent.rawValue)
                    }
                }
            if showModel {
                FlyoutRow(
                    title: Text("Model"), icon: .agent, value: modelValue, waits: pending.model != nil || pending.effort != nil || pending.context != nil,
                    agent: agent, open: flyoutBinding(.model), identifier: "\(stageId).agent.model",
                ) {
                    if let level = effortLevel {
                        EffortBars(level: level.index, count: level.count, height: 10)
                    }
                }
                .kodosiFlyout(isPresented: flyout == .model) { modelFlyout.chromeScope() }
            }
            if showFast {
                Toggle(isOn: Binding(get: { fast }, set: { deps.changeAgent(AgentSettings(fast: $0), in: session) })) {
                    HStack(spacing: 9) {
                        Image(icon: .bolt).font(scaled: 12.5, weight: .semibold).foregroundStyle(theme.colors.inkMuted)
                            .frame(width: 18)
                        Text("Fast mode").font(scaled: 13, weight: .medium)
                        if pending.fast != nil {
                            Image(icon: .clock).font(scaled: 10, weight: .semibold).foregroundStyle(theme.colors.inkFaint)
                                .help(String(localized: "\(agent.label) changes when it finishes its turn."))
                        }
                    }
                }
                .toggleStyle(KodosiSwitchStyle())
                .padding(.horizontal, 8).frame(height: 30)
                .accessibilityLabel(Text("Fast mode"))
                .accessibilityAddTraits(.isToggle)
                .accessibilityIdentifier("\(stageId).agent.fast")
                .closesFlyout($flyout)
            }
            if !live.permissions.isEmpty {
                FlyoutRow(
                    title: Text("Permissions"), icon: (permissions ?? .ask).symbol, value: permissions?.label ?? "",
                    waits: pending.permissions != nil, agent: agent, caution: permissions == .unrestricted,
                    open: flyoutBinding(.permissions), identifier: "\(stageId).agent.permissions",
                ) { EmptyView() }
                    .kodosiFlyout(isPresented: flyout == .permissions) { permissionsFlyout.chromeScope() }
            }
            if let output = shownOutput {
                FlyoutRow(
                    title: Text("Verbosity"), icon: .lines, value: output.label, waits: false, agent: agent,
                    open: flyoutBinding(.output), identifier: "\(stageId).agent.output",
                ) { EmptyView() }
                    .kodosiFlyout(isPresented: flyout == .output) { outputFlyout(output).chromeScope() }
            }
            if inSessionMenu {
                PanelMenuDivider()
            }
        }
    }

    private var modelValue: String {
        guard let model else { return String(localized: "Default") }
        let name = models?.models.first { $0.id == model }?.label ?? model
        guard let window = contexts.first(where: { $0.id == context }) else { return name }
        return "\(name) · \(window.label)"
    }

    private var effortLevel: (index: Int, count: Int)? {
        guard let models, let effort else { return nil }
        let levels = models.efforts(for: model)
        return levels.firstIndex { $0.id == effort }.map { ($0, levels.count) }
    }

    private func flyoutBinding(_ kind: Flyout) -> Binding<Bool> {
        Binding(get: { flyout == kind }, set: { flyout = $0 ? kind : flyout == kind ? nil : flyout })
    }

    private func change(_ change: AgentSettings) {
        deps.changeAgent(change, in: session)
        flyout = nil
        close()
    }

    private var modelFlyout: some View {
        VStack(spacing: 0) {
            if live.model {
                PickerList(
                    rows: modelRows, identifier: "\(stageId).agent.models", width: 310,
                    pick: { change(AgentSettings(model: $0)) }, close: { flyout = nil },
                )
            }
            if live.effort, let levels = models.map({ $0.efforts(for: model) }), !levels.isEmpty {
                Rectangle().fill(theme.colors.hairline.opacity(0.6)).frame(height: 0.5)
                EffortMeter(levels: levels, current: effort, auto: false) { effort in
                    if let effort {
                        change(AgentSettings(effort: effort))
                    }
                }
            }
            if live.context, contexts.count > 1 {
                Rectangle().fill(theme.colors.hairline.opacity(0.6)).frame(height: 0.5)
                ContextMeter(contexts: contexts, current: context, auto: false, identifier: "\(stageId).agent.context") { picked in
                    if let picked, picked != context {
                        change(AgentSettings(context: picked))
                    }
                }
            }
            note(keeps: live.keeps)
        }
        .frame(width: 310)
        .task { await launcher?.loadModels(agent.rawValue, ask: true) }
    }

    private var modelRows: [PickerRow] {
        guard let models else {
            let loading = launcher?.loadingModels.contains(agent.rawValue) ?? false
            return [PickerRow(
                id: "menu.models", kind: .note,
                title: loading ? String(localized: "Asking \(agent.label) for its models") : String(localized: "\(agent.label) lists no models"),
            )]
        }
        return models.models.map { option in
            PickerRow(
                id: option.id, title: option.label,
                subtitle: option.label.caseInsensitiveCompare(option.id) == .orderedSame ? nil : option.id,
                current: option.id == model,
            )
        }
    }

    private var permissionOptions: [AgentPermissions] {
        let known = launcher?.agent(agent.rawValue)?.permissions ?? []
        return AgentPermissions.allCases.filter { known.contains($0) || live.permissions.contains($0) || $0 == permissions }
    }

    private var permissionsFlyout: some View {
        VStack(spacing: 0) {
            ModeRow(
                title: String(localized: "Permissions"), identifier: "\(stageId).agent.permissions.modes",
                options: permissionOptions.map { option in
                    let enabled = live.permissions.contains(option)
                    return ModeRow.Option(
                        id: option.rawValue, label: option.label,
                        detail: enabled || option == permissions ? option.detail(for: agent)
                            : String(localized: "\(agent.label) takes this only when it starts."),
                        caution: option == .unrestricted, enabled: enabled,
                    )
                },
                current: permissions?.rawValue ?? "", pick: { id in
                    if let picked = AgentPermissions(rawValue: id), picked != permissions {
                        change(AgentSettings(permissions: picked))
                    }
                },
            )
            note(keeps: false)
        }
        .frame(width: 300)
    }

    private func outputFlyout(_ output: AgentOutput) -> some View {
        let known = launcher?.agent(agent.rawValue)?.outputs ?? []
        return ModeRow(
            title: String(localized: "Verbosity"), identifier: "\(stageId).agent.output.modes",
            options: AgentOutput.allCases.filter { known.contains($0) || $0 == output }.map { option in
                ModeRow.Option(
                    id: option.rawValue, label: option.label,
                    detail: option == output ? option.detail : String(localized: "\(agent.label) takes this only when it starts."),
                    caution: false, enabled: false,
                )
            },
            current: output.rawValue, pick: { _ in },
        )
        .frame(width: 300)
    }

    @ContentBuilder
    private func note(keeps: Bool) -> some View {
        let busy = session.working || session.needsUser
        if busy || keeps {
            Text(verbatim: [
                busy ? String(localized: "\(agent.label) changes when it finishes its turn.") : nil,
                keeps ? String(localized: "\(agent.label) also keeps the model, effort and fast mode the next time it starts.") : nil,
            ].compactMap(\.self).joined(separator: " "))
                .appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, 14).padding(.bottom, 12)
        }
    }
}

private struct FlyoutRow<Accessory: View>: View {
    @Environment(\.theme) private var theme
    let title: Text
    let icon: KodosiIcon
    let value: String
    let waits: Bool
    let agent: AgentKind
    var caution = false
    @Binding var open: Bool
    let identifier: String
    @ContentBuilder let accessory: () -> Accessory
    @State private var hovered = false

    var body: some View {
        let lit = hovered || open
        Button { open.toggle() } label: {
            HStack(spacing: 9) {
                Image(icon: icon).font(scaled: 12.5, weight: .semibold)
                    .foregroundStyle(caution ? theme.colors.caution : lit ? theme.colors.ink : theme.colors.inkMuted)
                    .frame(width: 18)
                title.font(scaled: 13, weight: .medium).foregroundStyle(theme.colors.ink).lineLimit(1)
                Spacer(minLength: 12)
                if waits {
                    Image(icon: .clock).font(scaled: 10, weight: .semibold).foregroundStyle(theme.colors.inkFaint)
                        .help(String(localized: "\(agent.label) changes when it finishes its turn."))
                        .transition(AnyTransition.pop)
                }
                Text(verbatim: value).appTextStyle(.caption).foregroundStyle(theme.colors.inkMuted).lineLimit(1).fixedSize()
                accessory()
                Image(icon: .chevronRight)
                    .font(scaled: 9, weight: .bold)
                    .foregroundStyle(lit ? theme.colors.inkMuted : theme.colors.inkFaint)
            }
            .padding(.horizontal, 8).frame(height: 30)
            .menuRowFace(lit: lit)
        }
        .buttonStyle(.plain)
        .onHover { inside in
            hovered = inside
            if inside {
                open = true
            }
        }
        .animation(theme.motion.snappy, value: waits)
        .accessibilityLabel(title)
        .accessibilityValue(Text(verbatim: value))
        .accessibilityAddTraits(open ? .isSelected : [])
        .accessibilityIdentifier(identifier)
    }
}

extension View {
    func closesFlyout(_ flyout: Binding<AgentActions.Flyout?>) -> some View {
        onHover { inside in
            if inside {
                flyout.wrappedValue = nil
            }
        }
    }
}
