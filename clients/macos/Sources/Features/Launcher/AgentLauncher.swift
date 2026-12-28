import KodosiApp
import KodosiBridge
import KodosiDesign
import SwiftUI

/// Where the person starts a session: on the start page, and over the window for a new one beside others.
struct AgentLauncher: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    var centered = false
    var focus = 0
    var close: (() -> Void)?
    @State private var showsAll = false
    @State private var opened: LauncherMenu?
    @State private var focusRequest = 1

    private static let bandHeight: CGFloat = 42
    private static let width: CGFloat = 680

    private var new: NewSession {
        deps.newSession
    }

    /// The list that is open. When it closes, the words get the keyboard back.
    private var menu: Binding<LauncherMenu?> {
        Binding { opened } set: { next in
            guard next != opened else { return }
            withAnimation(theme.motion.snappy) { opened = next }
            if next == nil { focusRequest += 1 }
        }
    }

    private var active: Bool {
        close != nil || (deps.workbench.section == .sessions && deps.workbench.keyboard.stageTakesKeys)
    }

    private var computer: String? {
        new.place?.computer
    }

    private var available: Bool {
        new.available
    }

    private var hasOtherComputers: Bool {
        computer != nil || !deps.power.startable.isEmpty || !deps.power.asleep.isEmpty
    }

    private var launcher: LauncherState {
        new.launcher
    }

    /// The colors of the terminal that it looks like.
    private var ink: AppTheme.Colors {
        theme.looking(deps.look.terminals).colors
    }

    private var choice: AgentChoice {
        launcher.choice
    }

    private var plan: LaunchPlan {
        new.plan
    }

    private var info: AgentInfo? {
        new.agent
    }

    /// What an open menu is about: the agent of a computer that can be reached.
    private var subject: String? {
        available ? "\(computer ?? "")|\(choice.agent ?? "")|\(info?.installed == true)" : nil
    }

    private var showsProjectControl: Bool {
        !deps.projects.entries.isEmpty || new.project != nil
    }

    private var projectName: String? {
        new.project.flatMap { deps.projects.project($0)?.name }
    }

    private var sharedMembers: [ProjectMemberEntry] {
        guard let project = new.project, let members = deps.projects.project(project)?.members else { return [] }
        let eligible = deps.people.eligibleFriendIds
        return members.filter { eligible.contains($0.userId) }
    }

    private var tabItems: [AgentTabs.Item] {
        let agents = launcher.agents ?? []
        let shown = agents.filter { $0.installed || showsAll || $0.agent == choice.agent }
        return shown.map { AgentTabs.Item(id: $0.agent, kind: $0.kind, installed: $0.installed) }
            + [AgentTabs.Item(id: "shell", kind: .shell, installed: true)]
    }

    var body: some View {
        VStack(alignment: .center, spacing: 12) {
            card
            if computer == nil {
                resumeKey
                    .transition(.opacity)
            }
            if let failure = new.failure {
                ErrorNote(message: failure).frame(maxWidth: Self.width).transition(.opacity)
                if new.missingProjectFolder {
                    Button("Try again") { Task { await new.loadProjectFolder() } }
                        .buttonStyle(.kodosi(.secondary, size: .small))
                }
            }
        }
        .animation(theme.motion.snappy, value: new.project)
        .animation(theme.motion.fade, value: computer == nil)
        .animation(theme.motion.fade, value: new.failure)
        .task(id: new.projectPlace) { await new.loadProjectFolder() }
        .task(id: available ? computer ?? "" : nil) {
            if available { _ = try? await launcher.folders() }
        }
        .onChange(of: subject) { menu.wrappedValue = nil }
        .onChange(of: focus, initial: true) { new.settle() }
        .onDisappear { new.leave() }
        .task(id: subject) {
            if available { await launcher.look(models: choice.agent, plan: choice.agent) }
        }
    }

    private var card: some View {
        let shape = RoundedRectangle(cornerRadius: Radius.lg, style: .continuous)
        let floating = close != nil
        return terminal
            .frame(idealWidth: Self.width, maxWidth: Self.width)
            .clipShape(shape)
            .background {
                shape.fill(ink.terminal)
                    .shadow(
                        color: theme.colors.shadow.opacity(floating ? (theme.isDark ? 0.64 : 0.28) : (theme.isDark ? 0.52 : 0.16)),
                        radius: floating ? 26 : 14,
                        x: floating ? 0 : 3,
                        y: floating ? 12 : 8,
                    )
            }
            .overlay {
                shape.strokeBorder(theme.colors.hairline.opacity(theme.isDark ? 0.72 : 0.9), lineWidth: 0.5)
                    .allowsHitTesting(false)
            }
            .accessibilityElement(children: .contain)
            .accessibilityIdentifier("launcher.preview")
    }

    private var terminal: some View {
        VStack(alignment: .leading, spacing: 0) {
            band
            VStack(alignment: .leading, spacing: 10) {
                commandLine
                LauncherPrompt(new: new, focusRequest: focus + focusRequest, submit: start)
                    .frame(maxWidth: .infinity, minHeight: centered ? 68 : 54, alignment: .topLeading)
                    .padding(.leading, 2)
                footer.disabled(!available)
            }
            .padding(.horizontal, 16)
            .padding(.top, 14)
            .padding(.bottom, 12)
            .frame(maxWidth: .infinity, alignment: .topLeading)
            .background(ink.terminal)
            .contentShape(Rectangle())
            .onTapGesture { focusRequest += 1 }
            LauncherNotes(
                project: projectName, members: sharedMembers, separate: plan.offersBothViews,
                reconnect: !available || (!deps.account.online && deps.account.hasOtherDevices) ? { deps.account.retryConnection() } : nil,
            )
        }
        .terminalScope(deps.look.terminals)
    }

    private var band: some View {
        HStack(alignment: .bottom, spacing: 8) {
            AgentTabs(
                items: tabItems, selection: choice.agent ?? "shell",
                hidden: (launcher.agents ?? []).count { !$0.installed && $0.agent != choice.agent },
                showsAll: $showsAll,
            ) { id in
                choose { new.choose(.tab(id == "shell" ? nil : id)) }
            }
            // The first list is simply there. It moves nothing.
            .transaction(value: launcher.agents == nil) { $0.disablesAnimations = true }
            .disabled(!available)
            .layoutPriority(1)
            Spacer(minLength: 6)
            if showsProjectControl {
                LauncherProjectKey(new: new, members: sharedMembers, tabs: tabItems.count, menu: menu)
                    .padding(.bottom, 5)
            }
            if let close {
                IconButton(title: "Close", symbol: .close, identifier: "launcher.close", size: 26, action: close)
                    .padding(.bottom, 5)
            }
        }
        .padding(.horizontal, 10)
        .frame(maxWidth: .infinity, minHeight: Self.bandHeight, maxHeight: Self.bandHeight, alignment: .bottomLeading)
        .background(ink.band)
    }

    private var commandLine: some View {
        HStack(spacing: 5) {
            if hasOtherComputers {
                LauncherComputerKey(new: new, menu: menu)
                Text(verbatim: "/")
                    .appTextStyle(.footnote)
                    .foregroundStyle(ink.inkFaint.opacity(0.6))
                    .accessibilityHidden(true)
            }
            LauncherFolderKey(new: new, menu: menu).disabled(!available)
            if let info, info.installed {
                LauncherProgram(info: info)
                if !info.addsAccounts, info.accounts.count == 1, let limit = plan.usage(of: plan.account) {
                    UsageDial(limit: limit, size: 24)
                        .tip(verbatim: limit.spokenWithReset)
                        .accessibilityIdentifier("launcher.usage")
                }
            }
            Spacer(minLength: 0)
        }
    }

    private var footer: some View {
        let options = HStack(spacing: 2) {
            if let info, info.installed {
                if info.accounts.count > 1 || info.addsAccounts {
                    LauncherAccountKey(info: info, new: new, menu: menu, change: change).transition(AnyTransition.pop)
                }
                if plan.listsModels || !plan.efforts.isEmpty || info.fast {
                    LauncherModelKey(info: info, new: new, menu: menu, change: change)
                        .layoutPriority(1)
                        .transition(AnyTransition.pop)
                }
                if info.permissions.count > 1 || !plan.outputs.isEmpty {
                    LauncherModesKey(info: info, new: new, menu: menu).transition(AnyTransition.pop)
                }
            }
        }
        .padding(.leading, -10)
        let controls = HStack(spacing: 8) {
            if let info, info.installed, info.chat {
                SessionFaceSwitch(face: Binding { SessionFace(chat: plan.chat) } set: { face in
                    if face != SessionFace(chat: plan.chat) { change { $0.chat = face == .chat } }
                }, identifier: "launcher.view")
                    .transition(AnyTransition.pop)
            }
            Button(action: start) {
                HStack(spacing: 7) {
                    Text(startTitle).fixedSize(horizontal: true, vertical: false)
                    Image(icon: .return).font(scaled: 11, weight: .bold).opacity(0.6)
                }
                .shimmer(new.starting)
            }
            .buttonStyle(.kodosi(.primary))
            .keyboardShortcut(.defaultAction)
            .disabled(!new.ready)
            .accessibilityIdentifier("launcher.start")
        }
        return ViewThatFits(in: .horizontal) {
            HStack(spacing: 8) {
                options
                Spacer(minLength: 4)
                controls
            }
            VStack(alignment: .leading, spacing: 8) {
                options
                controls.frame(maxWidth: .infinity, alignment: .trailing)
            }
        }
    }

    private var resumeKey: some View {
        Button {
            if let provider = choice.agent.flatMap(Provider.init) {
                deps.workbench.historyProvider = provider
            }
            deps.workbench.overlay = .history
        } label: {
            HStack(spacing: 6) {
                Image(icon: .history).font(scaled: 12, weight: .semibold)
                Text("Resume a conversation")
            }
        }
        .buttonStyle(.kodosi(close != nil ? .secondary : .ghost, size: .small))
        .accessibilityIdentifier("launcher.resume")
    }

    private var startTitle: LocalizedStringKey {
        guard let info else { return "Open" }
        return info.installed ? "Start" : "Install"
    }

    /// Every choice leads back to the words.
    private func choose(_ choice: () -> Void) {
        choice()
        deps.workbench.keyboard.stopWriting()
        if opened == nil { focusRequest += 1 } else { menu.wrappedValue = nil }
    }

    private func change(_ change: (inout AgentPick) -> Void) {
        choose { new.choose(change) }
    }

    private func start() {
        guard new.ready, active else { return }
        let project = new.project
        Task {
            guard let id = await new.start(), active else { return }
            close?()
            deps.opener.open(id, inProject: project)
        }
    }
}

/// The command line of the agent, as a terminal shows it.
private struct LauncherProgram: View {
    @Environment(\.theme) private var theme
    let info: AgentInfo

    var body: some View {
        let font = Font(ComposerTextField.commandFont(theme) as CTFont)
        Text(verbatim: "❯")
            .font(font)
            .foregroundStyle(theme.colors.accent)
            .padding(.leading, 4)
            .fixedSize()
            .layoutPriority(1)
            .accessibilityHidden(true)
        Text(verbatim: info.program)
            .font(font)
            .foregroundStyle(info.kind.commandInk(in: theme))
            .fixedSize()
            .layoutPriority(1)
    }
}
