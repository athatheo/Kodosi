import KodosiBridge
import KodosiDesign
import SwiftUI

extension View {
    func newSessionSheet(_ draft: Binding<NewSession?>) -> some View {
        modifier(NewSessionPresenter(draft: draft))
    }
}

private struct NewSessionPresenter: ViewModifier {
    @Environment(AppModel.self) private var model
    @Environment(\.openRoute) private var openRoute
    @Binding var draft: NewSession?
    @State private var started: String?

    func body(content: Content) -> some View {
        content
            .sheet(item: $draft, onDismiss: openStarted) { presented in
                NewSessionSheet(draft: presented) { started = $0 }
            }
            .onChange(of: draft?.id) { _, next in
                if next != nil {
                    model.asked = nil
                    started = nil
                }
            }
            .onChange(of: started.flatMap { model.sessions.session($0) } != nil) { openStarted() }
    }

    private func openStarted() {
        guard draft == nil, let started, model.sessions.session(started) != nil else { return }
        self.started = nil
        openRoute(SessionRoute(sessionId: started))
    }
}

struct NewSessionSheet: View {
    @Environment(AppModel.self) private var model
    @Environment(\.theme) private var theme
    @Environment(\.dismiss) private var dismiss
    @Environment(\.verticalSizeClass) private var height
    @Bindable var draft: NewSession
    @State private var folders: [FolderRoute] = []
    @State private var made = 0
    @FocusState private var typing: Bool
    let started: (String) -> Void

    private var computers: [String] {
        model.power.startable.map(\.deviceId)
    }

    var body: some View {
        NavigationStack(path: $folders) {
            Group {
                if draft.available {
                    form(draft.launcher).disabled(draft.starting)
                } else if let computer = draft.place?.computer, model.account.online {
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
                    }
                    .accessibilityIdentifier("terminals.new.offline")
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .sheetBar(Text("New session"), leave: .cancel("terminals.new.cancel", busy: draft.starting)) { dismiss() }
            .navigationDestination(for: FolderRoute.self) { folderPage($0) }
        }
        .onChange(of: computers, initial: true) { draft.stay() }
        .onChange(of: draft.available ? draft.place : nil) { folders.removeAll() }
        .onDisappear { draft.leave() }
        .presentationDetents([.large])
        .kodosiSheet()
        .interactiveDismissDisabled(draft.starting)
        .sensoryFeedback(.success, trigger: made)
    }

    private func folderPage(_ route: FolderRoute) -> some View {
        FolderPage(
            launcher: model.launcher(for: route.computer), computer: model.computerName(route.computer), path: route.path, current: draft.folder,
        ) { folder in
            folders.append(FolderRoute(computer: route.computer, path: folder))
        } pick: { folder, owner in
            draft.choose(folder: folder, on: owner)
            folders.removeAll()
        }
        .id(route.computer)
    }

    private func form(_ launcher: LauncherState) -> some View {
        let agent = draft.agent
        return ScrollView {
            VStack(alignment: .leading, spacing: 18) {
                programs(launcher, chosen: agent)
                    .animation(theme.motion.spring, value: launcher.agents)
                ListGroup {
                    if let computer = launcher.computer { computerRow(computer) }
                    folderRow(launcher)
                    if !model.projects.entries.isEmpty || draft.project != nil {
                        ChoiceRow(
                            title: String(localized: "Project"), value: model.projects.selectionLabel(draft.project),
                            values: model.projects.selectionIds(including: draft.project), selection: draft.project,
                            label: model.projects.selectionLabel, choose: { draft.project = $0 },
                            leading: { IconTile(symbol: .projects, tint: TileTint.blue, size: 28) },
                        )
                        .accessibilityIdentifier("terminals.new.project")
                    }
                    if let agent {
                        AgentRows(draft: draft, agent: agent)
                    }
                }
                .animation(theme.motion.spring, value: agent?.agent)
                if let failure = draft.failure {
                    ErrorNote(message: failure)
                        .transition(AnyTransition.rise)
                        .accessibilityIdentifier("terminals.new.failure")
                    if draft.missingProjectFolder {
                        Button("Try again") { Task { await draft.loadProjectFolder() } }
                            .buttonStyle(.kodosi(.secondary, size: .small))
                    }
                }
            }
            .padding(20)
            .frame(maxWidth: 560, alignment: .leading)
            .frame(maxWidth: .infinity)
        }
        .scrollDismissesKeyboard(.interactively)
        .safeAreaInset(edge: .bottom) { startBar(agent) }
        .task(id: draft.projectPlace) { await draft.loadProjectFolder() }
        .task(id: launcher.computer) { _ = try? await launcher.folders() }
        .task(id: "\(launcher.computer ?? "")|\(agent?.agent ?? "")") { await launcher.look(models: agent?.agent, plan: agent?.agent) }
    }

    private func programs(_ launcher: LauncherState, chosen: AgentInfo?) -> some View {
        let programs = launcher.installed.filter { !draft.chatOnly || $0.chat }
        return VStack(alignment: .leading, spacing: 10) {
            FlowLayout(spacing: 8) {
                if !draft.chatOnly {
                    ProgramChoice(id: "shell", kind: .shell, selected: chosen == nil) { draft.choose(.tab(nil)) }
                }
                ForEach(programs) { info in
                    ProgramChoice(id: info.agent, kind: info.kind, selected: chosen?.agent == info.agent) {
                        draft.choose(.tab(info.agent))
                    }
                    .transition(AnyTransition.pop)
                }
                if launcher.agents == nil, launcher.failure == nil {
                    ForEach(0 ..< 2, id: \.self) { _ in
                        SkeletonBlock(width: 112, height: 38, radius: 19)
                    }
                }
            }
            if launcher.agents == nil, let failure = launcher.failure {
                ErrorNote(message: failure)
            } else if draft.chatOnly, launcher.agents != nil, programs.isEmpty {
                ErrorNote(message: String(localized: "No agents on this computer support Chat."))
            }
        }
    }

    private func computerRow(_ computer: String) -> some View {
        LauncherComputerRow(computer: computer) { draft.choose(.computer($0)) }
            .accessibilityIdentifier("terminals.new.computer")
    }

    private func folderRow(_ launcher: LauncherState) -> some View {
        let folder = draft.folder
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

    private func startBar(_ agent: AgentInfo?) -> some View {
        let inline = height == .compact && typing && agent != nil && !draft.chatOnly
        let layout = inline ? AnyLayout(HStackLayout(spacing: 12)) : AnyLayout(VStackLayout(spacing: 12))
        return layout {
            if agent != nil, !draft.chatOnly {
                FirstPrompt(prompt: $draft.prompt, typing: $typing, inline: inline)
                    .transition(.opacity)
            }
            Button(action: start) {
                Text(draft.starting ? "Starting…" : startTitle(agent))
                    .lineLimit(2)
                    .multilineTextAlignment(.center)
                    .frame(maxWidth: .infinity)
                    .shimmer(draft.starting)
            }
            .buttonStyle(.kodosi(.primary, size: .large))
            .frame(maxWidth: inline ? 210 : .infinity)
            .disabled(!draft.ready)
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

    private func start() {
        typing = false
        Task {
            guard let id = await draft.start() else { return }
            made += 1
            started(id)
            dismiss()
        }
    }
}

private struct ProgramChoice: View {
    @Environment(\.theme) private var theme
    let id: String
    let kind: AgentKind
    let selected: Bool
    let choose: () -> Void

    var body: some View {
        Button(action: choose) {
            HStack(spacing: 8) {
                AgentMark(kind: kind, size: 22)
                Text(kind.label).appTextStyle(.subhead).foregroundStyle(selected ? theme.colors.ink : theme.colors.inkMuted)
                if selected {
                    Image(icon: .check).font(.system(size: 10, weight: .bold))
                        .foregroundStyle(theme.colors.accentStrong).transition(AnyTransition.pop)
                }
            }
            .padding(.leading, 8).padding(.trailing, 13).frame(minHeight: 38)
            .background {
                if selected {
                    RaisedBackground(shape: Capsule(), fill: theme.colors.lifted, elevation: .resting)
                } else {
                    WellBackground(shape: Capsule())
                }
            }
            .touchTarget()
        }
        .buttonStyle(PressScaleStyle())
        .animation(theme.motion.snappy, value: selected)
        .accessibilityLabel(Text(kind.label))
        .accessibilityAddTraits(selected ? .isSelected : [])
        .accessibilityIdentifier("terminals.new.agent.\(id)")
    }
}

private struct FirstPrompt: View {
    @Environment(\.theme) private var theme
    @Binding var prompt: String
    var typing: FocusState<Bool>.Binding
    let inline: Bool

    var body: some View {
        HStack(alignment: .top, spacing: 8) {
            Text(verbatim: "❯").foregroundStyle(theme.colors.accent).accessibilityHidden(true)
            TextField("First prompt", text: $prompt, prompt: Text("Type a task").foregroundStyle(theme.colors.inkFaint), axis: .vertical)
                .textFieldStyle(.plain)
                .lineLimit(1 ... (inline ? 2 : 6))
                .focused(typing)
                .foregroundStyle(theme.colors.ink)
                .tint(theme.colors.accent)
                .accessibilityLabel(Text("First prompt"))
                .accessibilityIdentifier("terminals.new.prompt")
        }
        .appTextStyle(.mono)
        .padding(.horizontal, 14)
        .padding(.vertical, inline ? 6 : 14)
        .frame(maxWidth: .infinity, minHeight: inline ? theme.scaled(KodosiButtonStyle.Size.large.height) : nil, alignment: .leading)
        .contentShape(Rectangle())
        .onTapGesture { typing.wrappedValue = true }
        .sessionTile(radius: Radius.lg)
    }
}

struct LauncherComputerRow: View {
    @Environment(AppModel.self) private var model
    let computer: String
    let choose: (String) -> Void

    var body: some View {
        let computers = model.power.startable.map(\.deviceId)
        let choices = computers.contains(computer) ? computers : [computer] + computers
        return ChoiceRow(
            title: String(localized: "Computer"), value: model.computerName(computer), values: choices, selection: computer,
            label: model.computerName, choose: choose,
            actions: model.power.asleep.map { asleep in
                let waking = asleep.busy == .waking
                return ChoiceAction(
                    id: "terminals.new.wake.\(asleep.deviceId)",
                    title: waking ? String(localized: "Waking \(asleep.label)…") : String(localized: "Wake \(asleep.label)"),
                    disabled: waking,
                ) { model.power.wake(asleep.deviceId) }
            },
            leading: { IconTile(symbol: .computer(model.power.system(of: computer)), tint: TileTint.graphite, size: 28) },
        )
    }
}
