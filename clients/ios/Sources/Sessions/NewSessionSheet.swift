import KodosiBridge
import KodosiDesign
import SwiftUI

extension View {
    func newSessionSheet(_ request: Binding<NewSessionRequest?>) -> some View {
        modifier(NewSessionPresenter(request: request))
    }
}

private struct NewSessionPresenter: ViewModifier {
    @Environment(AppModel.self) private var model
    @Environment(\.openRoute) private var openRoute
    @Binding var request: NewSessionRequest?
    @State private var started: String?

    func body(content: Content) -> some View {
        content
            .sheet(item: $request, onDismiss: openStarted) { presented in
                NewSessionSheet(request: presented, online: model.account.computers.map(\.deviceId)) { id in
                    if request?.id == presented.id { started = id }
                }
            }
            .onChange(of: request?.id) { _, next in
                if next != nil {
                    model.push.opened = nil
                    started = nil
                }
            }
            .onChange(of: started.flatMap { model.sessions.session($0) } != nil) { openStarted() }
    }

    private func openStarted() {
        guard request == nil, let started, model.sessions.session(started) != nil else { return }
        self.started = nil
        openRoute(SessionRoute(sessionId: started))
    }
}

struct NewSessionSheet: View {
    @Environment(AppModel.self) private var model
    @Environment(\.theme) private var theme
    @Environment(\.dismiss) private var dismiss
    @Environment(\.verticalSizeClass) private var height
    @State private var draft: NewSession
    @State private var folders: [FolderRoute] = []
    @State private var made = 0
    @FocusState private var typing: Bool
    let started: (String) -> Void

    init(request: NewSessionRequest, online: [String], started: @escaping (String) -> Void) {
        _draft = State(initialValue: NewSession(request: request, online: online))
        self.started = started
    }

    private var computers: [MyDeviceEntry] {
        model.account.computers
    }

    private var launcher: LauncherState? {
        guard let computer = draft.computer, computers.contains(where: { $0.deviceId == computer }) else { return nil }
        return model.launcher(for: computer)
    }

    var body: some View {
        NavigationStack(path: $folders) {
            Group {
                if let launcher {
                    form(launcher).disabled(draft.starting)
                } else if let computer = draft.computer, model.account.online {
                    VStack {
                        ListGroup { computerRow(computer) }
                            .disabled(draft.starting)
                            .padding(20)
                        Spacer()
                    }
                    .frame(maxWidth: 560)
                } else if !model.account.online, model.account.hasOtherDevices {
                    EmptyState(title: "Offline") {
                        IconTile(symbol: .offline, tint: TileTint.graphite, size: 56)
                    } actions: {
                        Button("Try again") { model.account.retryConnection() }
                            .buttonStyle(.kodosi(.secondary, size: .small))
                            .accessibilityIdentifier("terminals.new.unreachable.retry")
                    }
                    .accessibilityIdentifier("terminals.new.unreachable")
                } else {
                    EmptyState(title: "No computer is online", message: "Open Kodosi on one of your computers to start a session on it.") {
                        IconTile(symbol: .machines, tint: TileTint.graphite, size: 56)
                    } actions: {
                        EmptyView()
                    }
                    .accessibilityIdentifier("terminals.new.offline")
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(theme.colors.surface)
            .navigationTitle("New session")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }
                        .buttonStyle(.kodosi(.ghost, size: .small))
                        .fixedSize()
                        .disabled(draft.starting)
                        .accessibilityIdentifier("terminals.new.cancel")
                }
                .sharedBackgroundVisibility(.hidden)
            }
            .navigationDestination(for: FolderRoute.self) { route in
                folderPage(route)
            }
        }
        .onChange(of: computers.map(\.deviceId)) { _, online in draft.chooseDefault(from: online) }
        .onChange(of: launcher?.computer) { folders.removeAll() }
        .presentationDetents([.large])
        .kodosiSheet()
        .interactiveDismissDisabled(draft.starting)
        .sensoryFeedback(.success, trigger: made)
    }

    private func name(of computer: String?) -> String {
        guard let device = model.account.devices.first(where: { $0.deviceId == computer }) else { return String(localized: "Offline") }
        return model.account.onlineHosts.contains(device.deviceId) ? device.label : String(localized: "\(device.label) is offline")
    }

    private func folderPage(_ route: FolderRoute) -> some View {
        let launcher = model.launcher(for: route.computer)
        return FolderPage(
            launcher: launcher, computer: name(of: route.computer), path: route.path, current: draft.folder(in: launcher),
        ) { folder in
            folders.append(FolderRoute(computer: route.computer, path: folder))
        } pick: { folder, owner in
            draft.choose(folder: folder, in: owner)
            folders.removeAll()
        }
        .id(route.computer)
    }

    private func form(_ launcher: LauncherState) -> some View {
        let agent = draft.agent(in: launcher)
        let plan = agent.map { LaunchPlan(launcher: launcher, agent: $0.agent) }
        return ScrollView {
            VStack(alignment: .leading, spacing: 18) {
                programs(launcher, chosen: agent)
                    .animation(theme.motion.spring, value: launcher.catalog)
                ListGroup {
                    if let computer = launcher.computer { computerRow(computer) }
                    folderRow(launcher)
                    if !model.projects.entries.isEmpty || draft.projectId != nil {
                        ChoiceRow(
                            title: String(localized: "Project"), value: model.projects.selectionLabel(draft.projectId),
                            values: model.projects.selectionIds(including: draft.projectId), selection: draft.projectId,
                            label: model.projects.selectionLabel, choose: { draft.projectId = $0 },
                            leading: { IconTile(symbol: .projects, tint: TileTint.blue, size: 28) },
                        )
                        .accessibilityIdentifier("terminals.new.project")
                    }
                    if let agent, let plan {
                        agentRows(agent, plan: plan, launcher: launcher)
                    }
                }
                .animation(theme.motion.spring, value: agent?.agent)
                if let failure = draft.failure {
                    ErrorNote(message: failure)
                        .transition(AnyTransition.rise)
                        .accessibilityIdentifier("terminals.new.failure")
                }
            }
            .padding(20)
            .frame(maxWidth: 560, alignment: .leading)
            .frame(maxWidth: .infinity)
        }
        .scrollDismissesKeyboard(.interactively)
        .safeAreaInset(edge: .bottom) { startBar(launcher, agent: agent) }
        .task(id: launcher.computer) { await load(launcher) }
        .task(id: agent?.reportsUsage == true ? launcher.usageSourceID : nil) {
            if agent?.reportsUsage == true { await launcher.refreshUsage() }
        }
        .task(id: "\(launcher.computer ?? "")|\(agent?.agent ?? "")") {
            if let agent {
                await launcher.loadModels(agent.agent)
            }
        }
    }

    private func load(_ launcher: LauncherState, again: Bool = false) async {
        async let agents: Void = launcher.refresh(force: again)
        _ = try? await launcher.folders()
        await agents
    }

    private func programs(_ launcher: LauncherState, chosen: AgentInfo?) -> some View {
        let programs = launcher.installed.filter { !draft.chatOnly || $0.chat }
        return VStack(alignment: .leading, spacing: 10) {
            FlowLayout(spacing: 8) {
                if !draft.chatOnly {
                    ProgramChoice(id: "shell", kind: .shell, selected: chosen == nil) { launcher.choose(.tab(nil)) }
                }
                ForEach(programs) { info in
                    ProgramChoice(id: info.agent, kind: info.kind, selected: chosen?.agent == info.agent) {
                        launcher.choose(.tab(info.agent))
                    }
                    .transition(AnyTransition.pop)
                }
                if launcher.catalog == nil, launcher.failure == nil {
                    ForEach(0 ..< 2, id: \.self) { _ in
                        SkeletonBlock(width: 112, height: 38, radius: 19)
                    }
                }
            }
            if launcher.catalog == nil, let failure = launcher.failure {
                ErrorNote(message: failure)
                Button("Try again") { Task { await load(launcher, again: true) } }
                    .buttonStyle(.kodosi(.secondary, size: .small))
                    .accessibilityIdentifier("terminals.new.retry")
            } else if draft.chatOnly, launcher.catalog != nil, programs.isEmpty {
                ErrorNote(message: String(localized: "No agents on this computer support Chat."))
            }
        }
    }

    @ContentBuilder
    private func agentRows(_ agent: AgentInfo, plan: LaunchPlan, launcher: LauncherState) -> some View {
        if agent.accounts.count > 1 || agent.addsAccounts {
            accountRow(agent, plan: plan, launcher: launcher)
        } else if let limit = plan.usage(of: plan.account) {
            SheetRow(title: limit.window) {
                UsageRing(limit: limit).frame(width: 24, height: 24)
            } trailing: {
                UsagePercent(limit: limit)
            }
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(Text(verbatim: limit.spoken))
            .accessibilityIdentifier("terminals.new.usage")
        }
        if plan.listsModels {
            modelRow(agent, plan: plan, launcher: launcher)
        }
        if !plan.efforts.isEmpty {
            effortRow(plan, launcher: launcher)
        }
        if !plan.contexts.isEmpty {
            contextRow(plan, launcher: launcher)
        }
        if agent.fast {
            fastRow(agent, plan: plan, launcher: launcher)
        }
        if agent.chat, !draft.chatOnly {
            viewRow(agent, plan: plan, launcher: launcher)
        }
        if agent.permissions.count > 1 {
            permissionsRow(agent, plan: plan, launcher: launcher)
        }
        if !plan.outputs.isEmpty {
            outputRow(plan, launcher: launcher)
        }
    }

    private func computerRow(_ computer: String) -> some View {
        let online = computers.map(\.deviceId)
        let choices = online.contains(computer) ? online : [computer] + online
        return ChoiceRow(
            title: String(localized: "Computer"), value: name(of: computer), values: choices, selection: computer,
            label: { name(of: $0) }, choose: { draft.computer = $0 },
            actions: model.power.asleep(among: model.account.devices).map { device in
                let waking = model.power.computers[device.deviceId]?.busy == .waking
                return ChoiceAction(
                    id: "terminals.new.wake.\(device.deviceId)",
                    title: waking ? String(localized: "Waking \(device.label)…") : String(localized: "Wake \(device.label)"),
                    disabled: waking,
                ) { model.power.wake(device.deviceId) }
            },
            leading: { IconTile(symbol: .computer(model.power.system(of: computer)), tint: TileTint.graphite, size: 28) },
        )
        .accessibilityIdentifier("terminals.new.computer")
    }

    private func folderRow(_ launcher: LauncherState) -> some View {
        let folder = draft.folder(in: launcher)
        let places = launcher.places
        return NavigationLink(value: FolderRoute(computer: launcher.computer ?? "", path: nil)) {
            SheetRow(title: String(localized: "Folder"), subtitle: folder.map { places?.shown($0) ?? $0 } ?? "~", monoSubtitle: true) {
                IconTile(symbol: .folder, tint: TileTint.teal, size: 28)
            } trailing: {
                Disclosure()
            }
        }
        .buttonStyle(ListRowButtonStyle())
        .accessibilityIdentifier("terminals.new.folder")
    }

    private func accountRow(_ agent: AgentInfo, plan: LaunchPlan, launcher: LauncherState) -> some View {
        let account = plan.account
        let title = account?.title(program: agent.program) ?? ""
        return ChoiceRow(
            title: String(localized: "Account"), subtitle: account?.identity ?? String(localized: "Signs in when it starts"),
            value: title, values: agent.accounts.map(\.name), selection: account?.name ?? "",
            label: { name in agent.accounts.first { $0.name == name }?.title(program: agent.program) ?? name },
            choose: { name in choosePick(plan, launcher) { $0.account = name } },
            leading: {
                PersonAvatar(name: title, key: account?.signIn, size: 28,
                             color: agent.kind.tint(account: agent.accounts.firstIndex { $0.name == account?.name }))
            },
        )
        .accessibilityIdentifier("terminals.new.account")
    }

    private func modelRow(_ agent: AgentInfo, plan: LaunchPlan, launcher: LauncherState) -> some View {
        let ids: [String?] = [nil] + (plan.models?.models.map(\.id) ?? [plan.modelId].compactMap(\.self))
        let label = { (id: String?) in
            id.map { id in plan.models?.models.first { $0.id == id }?.label ?? id } ?? String(localized: "Default")
        }
        return ChoiceRow(
            title: String(localized: "Model"), value: label(plan.modelId),
            loading: plan.models == nil && launcher.loadingModels.contains(agent.agent),
            values: ids, selection: plan.modelId, label: label,
            choose: { model in choosePick(plan, launcher) { $0.model = model } },
            actions: plan.models == nil ? [ChoiceAction(
                id: "terminals.new.models", title: String(localized: "Load models"),
                disabled: launcher.loadingModels.contains(agent.agent),
            ) { Task { await launcher.loadModels(agent.agent, ask: true) } }] : [],
            leading: { IconTile(symbol: .agent, tint: agent.kind.tint, size: 28) },
        )
        .accessibilityIdentifier("terminals.new.model")
    }

    private func effortRow(_ plan: LaunchPlan, launcher: LauncherState) -> some View {
        let level = plan.efforts.firstIndex { $0.id == plan.effortId }
        let label = { (id: String?) in id.map { id in plan.efforts.first { $0.id == id }?.label ?? id } ?? String(localized: "Auto") }
        return ChoiceRow(
            title: String(localized: "Effort"), value: label(plan.effortId), values: [nil] + plan.efforts.map(\.id),
            selection: plan.effortId, label: label, choose: { effort in choosePick(plan, launcher) { $0.effort = effort } },
            leading: { IconTile(symbol: .gauge, tint: TileTint.amber, size: 28) },
            accessory: {
                if let level {
                    EffortBars(level: level, count: plan.efforts.count, height: 12).transition(AnyTransition.pop)
                }
            },
        )
        .accessibilityIdentifier("terminals.new.effort")
    }

    private func contextRow(_ plan: LaunchPlan, launcher: LauncherState) -> some View {
        let label = { (id: String?) in id.map { id in plan.contexts.first { $0.id == id }?.label ?? id } ?? String(localized: "Auto") }
        return ChoiceRow(
            title: String(localized: "Context window"),
            subtitle: plan.context?.costsMore == true ? String(localized: "Costs more with this model.") : nil,
            value: label(plan.contextId), values: [nil] + plan.contexts.map(\.id), selection: plan.contextId, label: label,
            choose: { context in choosePick(plan, launcher) { $0.context = context } },
            leading: { IconTile(symbol: .chip, tint: TileTint.blue, size: 28) },
        )
        .accessibilityIdentifier("terminals.new.context")
    }

    private func fastRow(_ agent: AgentInfo, plan: LaunchPlan, launcher: LauncherState) -> some View {
        SwitchRow(
            String(localized: "Fast mode"), subtitle: String(localized: "Answers faster and costs more."), symbol: .bolt,
            tint: agent.kind.tint, isOn: Binding(get: { plan.fast }, set: { fast in choosePick(plan, launcher) { $0.fast = fast } }),
        )
        .accessibilityIdentifier("terminals.new.fast")
    }

    private func permissionsRow(_ agent: AgentInfo, plan: LaunchPlan, launcher: LauncherState) -> some View {
        let permissions = plan.permissions
        return ChoiceRow(
            title: String(localized: "Permissions"), subtitle: permissions.detail(for: agent.kind), value: permissions.label,
            values: agent.permissions, selection: permissions, label: \.label,
            choose: { permissions in choosePick(plan, launcher) { $0.permissions = permissions } },
            leading: {
                IconTile(symbol: permissions.symbol, tint: permissions == .unrestricted ? TileTint.amber : agent.kind.tint, size: 28)
            },
        )
        .accessibilityIdentifier("terminals.new.permissions")
    }

    private func viewRow(_ agent: AgentInfo, plan: LaunchPlan, launcher: LauncherState) -> some View {
        let face = SessionFace(chat: plan.chat)
        return ChoiceRow(
            title: String(localized: "Opens in"), subtitle: face.opening(ownChat: agent.ownChat), value: face.label, values: [false, true],
            selection: plan.chat, label: { SessionFace(chat: $0).label },
            choose: { chat in choosePick(plan, launcher) { $0.chat = chat } },
            leading: { IconTile(symbol: face.symbol, tint: agent.kind.tint, size: 28) },
        )
        .accessibilityIdentifier("terminals.new.view")
    }

    private func outputRow(_ plan: LaunchPlan, launcher: LauncherState) -> some View {
        ChoiceRow(
            title: String(localized: "Verbosity"), subtitle: plan.output.detail, value: plan.output.label,
            values: plan.outputs, selection: plan.output, label: \.label,
            choose: { output in choosePick(plan, launcher) { $0.output = output } },
            leading: { IconTile(symbol: .lines, tint: TileTint.graphite, size: 28) },
        )
        .accessibilityIdentifier("terminals.new.output")
    }

    private func choosePick(_ plan: LaunchPlan, _ launcher: LauncherState, _ change: (inout AgentPick) -> Void) {
        guard var pick = plan.shown else { return }
        change(&pick)
        launcher.choose(.pick(pick))
    }

    private func startBar(_ launcher: LauncherState, agent: AgentInfo?) -> some View {
        let inline = height == .compact && typing && agent != nil && !draft.chatOnly
        let layout = inline ? AnyLayout(HStackLayout(spacing: 12)) : AnyLayout(VStackLayout(spacing: 12))
        return layout {
            if agent != nil, !draft.chatOnly {
                FirstPrompt(prompt: $draft.prompt, typing: $typing, inline: inline)
                    .transition(.opacity)
            }
            Button { start(launcher, agent: agent?.agent) } label: {
                Text(draft.starting ? "Starting…" : startTitle(agent))
                    .lineLimit(2)
                    .multilineTextAlignment(.center)
                    .frame(maxWidth: .infinity)
                    .shimmer(draft.starting)
            }
            .buttonStyle(.kodosi(.primary, size: .large))
            .frame(maxWidth: inline ? 210 : .infinity)
            .disabled(draft.starting || !draft.ready(in: launcher))
            .accessibilityIdentifier("terminals.new.start")
        }
        .padding(.horizontal, 20)
        .padding(.top, 8)
        .padding(.bottom, inline ? 8 : 12)
        .frame(maxWidth: 560)
        .frame(maxWidth: .infinity)
        .background(theme.colors.surface)
    }

    private func startTitle(_ agent: AgentInfo?) -> LocalizedStringKey {
        if draft.chatOnly, agent == nil { return "New session" }
        return agent.map { "Start \($0.kind.label)" } ?? "Open a terminal"
    }

    private func start(_ launcher: LauncherState, agent: String?) {
        typing = false
        let epoch = model.accountEpoch
        Task {
            guard epoch == model.accountEpoch, self.launcher === launcher, draft.agent(in: launcher)?.agent == agent,
                  let id = await draft.start(in: launcher, on: model.sessions), epoch == model.accountEpoch else { return }
            made += 1
            started(id)
            dismiss()
        }
    }
}
