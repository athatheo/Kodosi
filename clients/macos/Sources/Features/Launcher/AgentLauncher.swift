import KodosiBridge
import KodosiDesign
import SwiftUI

struct AgentLauncher: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    private let initialProjectId: String?
    var defaultFolder: String?
    var centered = false
    var focus = 0
    var started: () -> Void = {}
    var close: (() -> Void)?
    @State private var projectId: String?
    @State private var showsAll = false
    @State private var menu: LauncherMenu?
    @State private var adding = false
    @State private var saving: UUID?
    @State private var addError: String?
    @State private var launch: UUID?
    @State private var pickingFolder: Task<Void, Never>?
    @State private var error: String?
    @State private var focusRequest = 1

    private static let bandHeight: CGFloat = 42
    private static let width: CGFloat = 680

    private var starting: Bool { launch != nil }

    private var active: Bool {
        close != nil || (deps.workbench.section == .sessions && deps.workbench.stageTakesKeys)
    }

    init(
        projectId: String? = nil, defaultFolder: String? = nil, centered: Bool = false, focus: Int = 0,
        started: @escaping () -> Void = {}, close: (() -> Void)? = nil,
    ) {
        initialProjectId = projectId
        _projectId = State(initialValue: projectId)
        self.defaultFolder = defaultFolder
        self.centered = centered
        self.focus = focus
        self.started = started
        self.close = close
    }

    private var computer: String? {
        draft.computer(preferred: deps.settings.lastComputer, online: deps.account.computers)
    }

    private var available: Bool {
        guard let computer else { return true }
        return deps.account.computers.contains { $0.deviceId == computer }
    }

    private var asleep: [MyDeviceEntry] {
        deps.power.asleep(among: deps.account.devices)
    }

    private var hasOtherComputers: Bool {
        computer != nil || !deps.account.computers.isEmpty || !asleep.isEmpty
    }

    private var computerName: String {
        guard let computer else { return String(localized: "This Mac") }
        guard let device = deps.account.devices.first(where: { $0.deviceId == computer }) else { return String(localized: "Offline") }
        let name = deps.deviceLabels.device(device)
        return available ? name : String(localized: "\(name) is offline")
    }

    private var launcher: LauncherState {
        deps.launcher(for: computer)
    }

    private var draft: LauncherDraft {
        deps.workbench.launcherDraft
    }

    private func input(_ field: WritableKeyPath<LauncherDraft, String>) -> Binding<String> {
        let computer = computer
        return Binding(get: { draft[keyPath: field] }, set: { words in
            var next = draft
            next.select(computer)
            next[keyPath: field] = words
            deps.workbench.launcherDraft = next
        })
    }

    private var folder: String? {
        draft.folder ?? defaultFolder
    }

    private var terminalTheme: AppTheme {
        let base = AppTheme(look: deps.terminalLook)
        return AppTheme(colors: base.colors, motion: theme.motion, isDark: base.isDark, textScale: theme.textScale, appFont: theme.appFont)
    }

    private var ink: AppTheme.Colors {
        terminalTheme.colors
    }

    private var choice: AgentChoice {
        launcher.choice
    }

    private var plan: LaunchPlan {
        LaunchPlan(launcher: launcher)
    }

    private var info: AgentInfo? {
        plan.info
    }

    private var directory: String? {
        if let computer {
            return draft.remoteFolders[computer] ?? launcher.places?.recent.first
        }
        return folder ?? deps.settings.lastWorkingDir ?? deps.storageBootstrap.defaultWorkingDirectory?.path
    }

    private var ready: Bool {
        guard available else { return false }
        guard let info else { return choice.agent == nil }
        return !info.installed || plan.start != nil
    }

    private var showsProjectControl: Bool {
        !deps.projects.entries.isEmpty || projectId != nil
    }

    private var projectName: String? {
        projectId.flatMap { deps.projects.project($0)?.name }
    }

    private var sharedMembers: [ProjectMemberEntry] {
        guard let projectId else { return [] }
        return (deps.projects.details[projectId]?.members ?? []).filter { $0.userId != deps.projects.userId }
    }

    private var sharedPeople: [AvatarStack.Person] {
        sharedMembers.map { AvatarStack.Person(id: $0.userId, name: $0.personName) }
    }

    private var tabItems: [AgentTabs.Item] {
        let agents = launcher.catalog?.agents ?? []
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
            if let error {
                ErrorNote(message: error).frame(maxWidth: Self.width).transition(.opacity)
            }
        }
        .animation(theme.motion.snappy, value: projectId)
        .animation(theme.motion.fade, value: computer == nil)
        .animation(theme.motion.fade, value: error)
        .task(id: available ? computer ?? "" : nil) {
            guard available else { return }
            let launcher = launcher
            await launcher.refresh()
            guard !Task.isCancelled else { return }
            _ = try? await launcher.folders()
        }
        .onChange(of: computer) { closeMenu() }
        .onChange(of: focus, initial: true) {
            if !available { deps.workbench.launcherDraft.releaseEmptyTarget() }
        }
        .onDisappear {
            launch = nil
            saving = nil
            pickingFolder?.cancel()
            pickingFolder = nil
        }
        .onChange(of: available) { closeMenu() }
        .onChange(of: initialProjectId) { _, next in projectId = next }
        .onChange(of: deps.projects.userId) { projectId = nil }
        .task(id: projectId) {
            if let projectId, deps.projects.details[projectId] == nil {
                try? await deps.projects.loadDetail(projectId)
            }
        }
        .task(id: available ? launcher.usageSourceID : nil) {
            if available { await launcher.refreshUsage() }
        }
        .task(id: available ? "\(computer ?? "")|\(choice.agent ?? "")|\(info?.installed == true)" : nil) {
            if available, let agent = choice.agent {
                await launcher.loadModels(agent)
            }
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
                promptBody
                footer.disabled(!available)
            }
            .padding(.horizontal, 16)
            .padding(.top, 14)
            .padding(.bottom, 12)
            .frame(maxWidth: .infinity, alignment: .topLeading)
            .background(ink.terminal)
            .contentShape(Rectangle())
            .onTapGesture { focusRequest += 1 }
            bottomStrip
        }
        .terminalScope(deps.terminalLook)
    }

    private var band: some View {
        HStack(alignment: .bottom, spacing: 8) {
            AgentTabs(
                items: tabItems, selection: choice.agent ?? "shell",
                hidden: (launcher.catalog?.agents ?? []).count { !$0.installed && $0.agent != choice.agent },
                showsAll: $showsAll,
            ) { id in
                choose(.tab(id == "shell" ? nil : id))
                closeMenu()
            }
            .disabled(!available)
            .layoutPriority(1)
            Spacer(minLength: 6)
            if showsProjectControl {
                projectKey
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
                computerKey
                Text(verbatim: "/")
                    .appTextStyle(.footnote)
                    .foregroundStyle(ink.inkFaint.opacity(0.6))
                    .accessibilityHidden(true)
            }
            folderKey.disabled(!available)
            if let info, info.installed {
                Text(verbatim: "❯")
                    .font(Font(PromptTextView.font(terminalTheme) as CTFont))
                    .foregroundStyle(ink.accent)
                    .padding(.leading, 4)
                    .fixedSize()
                    .layoutPriority(1)
                    .accessibilityHidden(true)
                Text(verbatim: info.program)
                    .font(Font(PromptTextView.font(terminalTheme) as CTFont))
                    .foregroundStyle(info.kind.commandInk(in: terminalTheme))
                    .fixedSize()
                    .layoutPriority(1)
                if !info.addsAccounts, info.accounts.count == 1, let limit = plan.usage(of: plan.account) {
                    UsageDial(limit: limit, size: 24)
                        .tip(verbatim: limit.spokenWithReset)
                        .accessibilityIdentifier("launcher.usage")
                }
            }
            Spacer(minLength: 0)
        }
    }

    private var promptBody: some View {
        Group {
            if let info, !info.installed {
                HStack(spacing: 6) {
                    Text(verbatim: "❯")
                        .foregroundStyle(ink.accent)
                    Text(verbatim: info.install)
                        .foregroundStyle(ink.inkMuted)
                        .lineLimit(2)
                    PromptCursor(line: info.install)
                }
                .font(Font(PromptTextView.font(terminalTheme) as CTFont))
            } else if let info {
                PromptField(
                    text: input(\.prompt),
                    hint: String(localized: "Ask \(info.kind.label)…"),
                    label: String(localized: "First prompt"),
                    monospaced: false,
                    focus: focus + focusRequest,
                    submit: start,
                )
                .accessibilityIdentifier("launcher.prompt")
            } else {
                HStack(alignment: .top, spacing: 7) {
                    Text(verbatim: "❯")
                        .font(Font(PromptTextView.font(terminalTheme) as CTFont))
                        .foregroundStyle(ink.accent)
                        .controlHeight(PromptTextView.rowHeight)
                        .accessibilityHidden(true)
                    PromptField(
                        text: input(\.command),
                        hint: String(localized: "Type a command"),
                        label: String(localized: "Command"),
                        monospaced: true,
                        focus: focus + focusRequest,
                        submit: start,
                    )
                    .accessibilityIdentifier("launcher.prompt")
                }
            }
        }
        .frame(maxWidth: .infinity, minHeight: centered ? 68 : 54, alignment: .topLeading)
        .padding(.leading, 2)
    }

    private var footer: some View {
        let options = HStack(spacing: 2) {
            if let info, info.installed {
                if info.accounts.count > 1 || info.addsAccounts {
                    accountKey(info).transition(AnyTransition.pop)
                }
                if plan.listsModels || !plan.efforts.isEmpty || info.fast {
                    modelKey(info)
                        .layoutPriority(1)
                        .transition(AnyTransition.pop)
                }
                if info.permissions.count > 1 || !plan.outputs.isEmpty {
                    modesKey(info).transition(AnyTransition.pop)
                }
            }
        }
        .padding(.leading, -10)
        let controls = HStack(spacing: 8) {
            if let info, info.installed, info.chat {
                LauncherViewSwitch(chat: plan.chat) { chat in
                    choosePick { $0.chat = chat }
                    closeMenu()
                }
                .transition(AnyTransition.pop)
            }
            Button(action: start) {
                HStack(spacing: 7) {
                    Text(startTitle).fixedSize(horizontal: true, vertical: false)
                    Image(icon: .return).font(scaled: 11, weight: .bold).opacity(0.6)
                }
                .shimmer(starting)
            }
            .buttonStyle(.kodosi(.primary))
            .keyboardShortcut(.defaultAction)
            .disabled(starting || !ready)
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

    private var bottomStrip: some View {
        let offline = !available || (!deps.account.online && deps.account.hasOtherDevices)
        let shared = projectName != nil && !sharedMembers.isEmpty
        let separate = plan.offersBothViews
        return VStack(spacing: 0) {
            if offline {
                HStack(spacing: 7) {
                    Image(icon: .warning).font(scaled: 12, weight: .semibold).foregroundStyle(ink.caution)
                    Text("Offline").appTextStyle(.footnote).foregroundStyle(ink.caution)
                        .accessibilityIdentifier("launcher.offline")
                    Spacer(minLength: 8)
                    Button("Try again") { deps.account.retryConnection() }
                        .buttonStyle(.kodosi(.ghost, size: .small))
                        .accessibilityIdentifier("launcher.offline.retry")
                }
                .padding(.horizontal, 16)
                .padding(.vertical, 6)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(ink.band)
                .overlay(alignment: .top) { Rectangle().fill(ink.hairline.opacity(0.6)).frame(height: 0.5) }
                .transition(.opacity)
            }
            if let projectName, !sharedMembers.isEmpty {
                let names = sharedMembers.map(\.personName).formatted(.list(type: .and))
                HStack(spacing: 7) {
                    Image(icon: .shared.fill).font(scaled: 12, weight: .semibold).foregroundStyle(ink.accentStrong)
                    Text("Shared in \(projectName) — \(names) can view and type in this session.")
                        .appTextStyle(.footnote)
                        .foregroundStyle(ink.accentStrong)
                        .fixedSize(horizontal: false, vertical: true)
                }
                .padding(.horizontal, 16)
                .padding(.vertical, 7)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(ink.accentSoft)
                .overlay(alignment: .top) { Rectangle().fill(ink.hairline.opacity(0.6)).frame(height: 0.5) }
                .accessibilityIdentifier("launcher.project.shared")
                .transition(.opacity)
            }
            if separate {
                Text("Terminal and chat use separate conversations.")
                    .appTextStyle(.footnote)
                    .foregroundStyle(ink.inkMuted)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.horizontal, 16)
                    .padding(.vertical, 7)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(ink.band)
                    .overlay(alignment: .top) { Rectangle().fill(ink.hairline.opacity(0.6)).frame(height: 0.5) }
                    .accessibilityIdentifier("launcher.start.note")
                    .transition(.opacity)
            }
        }
        .animation(theme.motion.fade, value: "\(offline)|\(shared)|\(separate)")
    }

    private var resumeKey: some View {
        Button {
            deps.workbench.launcher = nil
            deps.workbench.showsHistory = true
        } label: {
            HStack(spacing: 6) {
                Image(icon: .history).font(scaled: 12, weight: .semibold)
                Text("Resume a conversation")
            }
        }
        .buttonStyle(.kodosi(close != nil ? .secondary : .ghost, size: .small))
        .accessibilityIdentifier("launcher.resume")
    }

    private var projectKey: some View {
        let crowded = tabItems.count > 5
        let compact = tabItems.count > 4
        return Group {
            if let id = projectId {
                LauncherPopKey(
                    title: projectName ?? String(localized: "Project"),
                    maxWidth: crowded ? 68 : compact ? 92 : 132,
                    open: menu == .project,
                    identifier: "launcher.project",
                    label: String(localized: "Project"),
                ) {
                    ProjectSigil(key: id, size: 15)
                } accessory: {
                    if !sharedPeople.isEmpty {
                        AvatarStack(people: sharedPeople, size: 15, limit: crowded ? 1 : compact ? 2 : 3, ring: ink.band)
                    }
                } action: {
                    toggle(.project)
                }
            } else {
                IconButton(
                    title: "Put in a project", symbol: .projects, identifier: "launcher.project", size: 26,
                    open: menu == .project,
                ) {
                    toggle(.project)
                }
            }
        }
        .disabled(starting)
        .kodosiPopover(isPresented: presented(.project), alignment: .trailing) {
            PickerList(
                rows: LauncherMenu.projects(
                    deps.projects.entries, details: deps.projects.details,
                    userId: deps.projects.userId, current: projectId,
                ),
                identifier: "launcher.list.project", width: 268, pick: pick, close: closeMenu,
            )
        }
    }

    private var computerKey: some View {
        let system: ComputerPower.System? = computer == nil ? .mac : deps.power.system(of: computer)
        return LauncherPopKey(
            title: computerName, maxWidth: 150, open: menu == .computer,
            identifier: "launcher.computer", label: String(localized: "Computer"),
        ) {
            Image(icon: .computer(system))
                .font(scaled: 11, weight: .semibold)
                .foregroundStyle(ink.inkMuted)
        } action: {
            toggle(.computer)
        }
        .kodosiPopover(isPresented: presented(.computer), alignment: .leading) {
            PickerList(
                rows: LauncherMenu.computers(
                    deps.account.computers, asleep: asleep, power: deps.power.computers,
                    current: computer, labels: deps.deviceLabels,
                ),
                identifier: "launcher.list.computer", width: 250, pick: pick, close: closeMenu,
            )
            .truncationMode(.middle)
        }
    }

    @ContentBuilder
    private var folderKey: some View {
        if let computer {
            let places = launcher.places
            LauncherPopKey(
                title: directory.map { places?.shown($0) ?? $0 } ?? "~",
                monospaced: true, maxWidth: 230, open: menu == .folder,
                identifier: "launcher.folder", label: String(localized: "Folder"),
                help: directory.map { places?.shown($0) ?? $0 },
            ) {
                Image(icon: .folder.fill).font(scaled: 11, weight: .semibold).foregroundStyle(TileTint.teal)
            } action: {
                toggle(.folder)
            }
            .kodosiPopover(isPresented: presented(.folder), alignment: .leading) {
                RemoteFolders(launcher: launcher, computer: computerName, system: deps.power.system(of: computer), current: directory) { path in
                    guard self.computer == computer, available else { return }
                    deps.workbench.launcherDraft.select(computer)
                    deps.workbench.launcherDraft.remoteFolders[computer] = path
                    closeMenu()
                } close: {
                    closeMenu()
                }
            }
        } else {
            LauncherPopKey(
                title: directory.map(tilde) ?? "~",
                monospaced: true, maxWidth: 230, open: menu == .folder,
                identifier: "launcher.folder", label: String(localized: "Folder"),
                help: directory.map(tilde),
            ) {
                Image(icon: .folder.fill).font(scaled: 11, weight: .semibold).foregroundStyle(TileTint.teal)
            } action: {
                toggle(.folder)
            }
            .kodosiPopover(isPresented: presented(.folder), alignment: .leading) {
                RecentFolders(
                    rows: LauncherMenu.folders(
                        recentFolders(deps, chosen: folder, saved: launcher.places?.recent), places: launcher.places, current: directory,
                    ),
                    pick: pick, close: closeMenu,
                )
                .task { _ = try? await launcher.folders() }
            }
        }
    }

    private func presented(_ kind: LauncherMenu) -> Binding<Bool> {
        Binding {
            menu == kind
        } set: { shown in
            if !shown, menu == kind {
                closeMenu()
            }
        }
    }

    private func toggle(_ kind: LauncherMenu) {
        guard menu != kind else { return closeMenu() }
        if kind == .account {
            Task { await launcher.refreshUsage() }
        } else if kind == .project {
            Task { await deps.projects.prefetchDetails() }
        }
        withAnimation(theme.motion.snappy) {
            menu = kind
            adding = false
            addError = nil
        }
    }

    private func closeMenu() {
        guard menu != nil else { return }
        withAnimation(theme.motion.snappy) {
            menu = nil
            adding = false
            saving = nil
            addError = nil
        }
        focusRequest += 1
    }

    private func pick(_ id: String) {
        guard let menu else { return }
        switch menu.pick(id) {
        case let .computer(id):
            deps.workbench.launcherDraft.select(id)
            deps.settings.lastComputer = id
            deps.settings.save()
        case let .wake(id):
            deps.power.wake(id)
            return
        case let .folder(path):
            deps.workbench.launcherDraft.select(computer)
            deps.workbench.launcherDraft.folder = path
        case .anotherFolder:
            closeMenu()
            let epoch = deps.accountEpoch
            let revision = deps.workbench.launcherRevision
            let request = deps.workbench.launcher
            pickingFolder?.cancel()
            pickingFolder = Task { [directory] in
                if let selected = await pickWorkingDirectory(initialDirectory: directory),
                   !Task.isCancelled, epoch == deps.accountEpoch, active,
                   deps.workbench.launcher == request, deps.workbench.launcherRevision == revision, computer == nil
                {
                    deps.workbench.launcherDraft.select(nil)
                    deps.workbench.launcherDraft.folder = selected
                }
            }
            return
        case let .project(id):
            projectId = id
        case .newAccount:
            withAnimation(theme.motion.snappy) { adding = true }
            return
        case let .account(name):
            choosePick { $0.account = name }
        case let .model(model):
            choosePick { $0.model = model }
        case let .permissions(permissions):
            choosePick { $0.permissions = permissions }
            return
        case let .output(output):
            choosePick { $0.output = output }
            return
        }
        closeMenu()
    }

    private func add(_ name: String, to info: AgentInfo) {
        guard saving == nil, available else { return }
        let attempt = UUID()
        let request = deps.workbench.launcher
        let epoch = deps.accountEpoch
        let owner = launcher
        saving = attempt
        addError = nil
        Task {
            defer { if saving == attempt { saving = nil } }
            guard epoch == deps.accountEpoch, saving == attempt else { return }
            do {
                let account = try await owner.addAccount(info.agent, name: name)
                guard saving == attempt, epoch == deps.accountEpoch, request == deps.workbench.launcher,
                      owner === launcher, choice.agent == info.agent, available else { return }
                choosePick { $0.account = account.name }
                closeMenu()
            } catch {
                guard saving == attempt, epoch == deps.accountEpoch, request == deps.workbench.launcher,
                      owner === launcher, choice.agent == info.agent, available else { return }
                withAnimation(theme.motion.fade) { addError = error.localizedDescription }
            }
        }
    }

    private var startTitle: LocalizedStringKey {
        guard let info else { return "Open" }
        return info.installed ? "Start" : "Install"
    }

    private func choose(_ change: AgentChoiceChange) {
        guard available else { return }
        deps.workbench.launcherDraft.select(computer)
        launcher.choose(change)
        focusRequest += 1
    }

    private func choosePick(_ change: (inout AgentPick) -> Void) {
        guard var pick = plan.shown else { return }
        change(&pick)
        choose(.pick(pick))
    }

    private func start() {
        guard !starting, ready, active else { return }
        let agent = plan.start
        let info = info
        let words = (info == nil ? draft.command : draft.prompt).trimmingCharacters(in: .whitespacesAndNewlines)
        let installed = info?.installed == true
        let command: String? = if let info {
            info.installed ? nil : info.install
        } else {
            words.isEmpty ? nil : words
        }
        let first = installed && !words.isEmpty ? words : nil
        let request = deps.workbench.launcher
        let revision = deps.workbench.launcherRevision
        let choice = choice
        let epoch = deps.accountEpoch
        let attempt = UUID()
        launch = attempt
        error = nil
        Task { [directory, computer, launcher, projectId] in
            defer { if launch == attempt { launch = nil } }
            guard epoch == deps.accountEpoch else { return }
            do {
                let id = try await deps.createSession(
                    directory: directory, computer: computer, projectId: projectId,
                    command: command, agent: agent, prompt: first, activate: false,
                )
                guard let id, launch == attempt, epoch == deps.accountEpoch, request == deps.workbench.launcher,
                      revision == deps.workbench.launcherRevision, launcher.choice == choice, self.projectId == projectId else { return }
                if installed || info == nil {
                    deps.workbench.finishLaunch(revision: revision, on: computer, agent: agent != nil)
                }
                self.projectId = nil
                guard active else { return }
                started()
                deps.activateSession(id, inProject: projectId)
            } catch RuntimeError.refused {
            } catch {
                guard launch == attempt, epoch == deps.accountEpoch, request == deps.workbench.launcher,
                      revision == deps.workbench.launcherRevision, launcher.choice == choice, self.projectId == projectId, active else { return }
                withAnimation(theme.motion.fade) { self.error = error.localizedDescription }
                await launcher.refresh(force: true)
            }
        }
    }
}

private extension AgentLauncher {
    func accountKey(_ info: AgentInfo) -> some View {
        let account = plan.account
        let fallback = account?.title(program: info.program) ?? String(localized: "Account")
        let singleDefault = info.accounts.count <= 1 && (account == nil || account?.name == info.program || account?.name == "default")
        let title = singleDefault ? String(localized: "Account") : fallback
        let initial = String((account?.identity ?? title).prefix(1))
        let usage = plan.usage(of: account)
        let loading = plan.loadsUsage(of: account)
        let help = [account?.identity, usage?.spoken].compactMap(\.self).joined(separator: "\n")
        return LauncherFactKey(
            title: title, open: menu == .account, identifier: "launcher.account",
            label: String(localized: "Account"), help: help.isEmpty ? nil : help,
        ) {
            AccountMark(
                initial: initial, key: account?.signIn ?? "", signedIn: account?.identity != nil,
                size: usage == nil && !loading ? 16 : 19, usage: usage, loading: loading,
                tint: info.kind.tint(account: info.accounts.firstIndex { $0.name == account?.name }),
            )
        } action: {
            toggle(.account)
        }
        .kodosiPopover(isPresented: presented(.account), alignment: .leading) {
            if adding {
                NewAccountForm(
                    agent: info.kind.label, folder: info.accounts.first?.folder ?? "~/.\(info.program)", error: addError, saving: saving != nil,
                ) { add($0, to: info) }
            } else {
                PickerList(
                    rows: LauncherMenu.accounts(plan),
                    identifier: "launcher.list.account", width: 330, pick: pick, close: closeMenu,
                )
            }
        }
    }

    func modesKey(_ info: AgentInfo) -> some View {
        let permissions = plan.permissions
        let output = info.outputs.isEmpty ? info.defaultOutput : plan.output
        let caution = permissions == .unrestricted
        let title = if !plan.outputs.isEmpty, output != info.defaultOutput {
            "\(permissions.label) · \(output.label)"
        } else {
            permissions.label
        }
        return LauncherFactKey(
            title: title, caution: caution, open: menu == .modes,
            identifier: "launcher.modes", label: String(localized: "Permissions"),
            help: permissions.detail(for: info.kind),
        ) {
            if caution {
                Image(icon: permissions.symbol).font(scaled: 11, weight: .semibold).foregroundStyle(ink.caution)
            }
        } action: {
            toggle(.modes)
        }
        .kodosiPopover(isPresented: presented(.modes), alignment: .leading) {
            LauncherModes(info: info, permissions: permissions, output: output, outputs: plan.outputs, pick: pick)
        }
    }

    func modelKey(_ info: AgentInfo) -> some View {
        let named = plan.model?.label ?? plan.modelId
        let title = named ?? String(localized: "Model")
        let level = plan.efforts.firstIndex { $0.id == plan.effortId }
        let context = plan.context
        return LauncherFactKey(
            title: title,
            value: [title, level.map { plan.efforts[$0].label }, context?.label].compactMap(\.self).joined(separator: ", "),
            loading: plan.models == nil && launcher.loadingModels.contains(info.agent),
            open: menu == .model, identifier: "launcher.model", label: String(localized: "Model and effort"),
        ) {
            EmptyView()
        } accessory: {
            if let level {
                EffortBars(level: level, count: plan.efforts.count, height: 10)
                    .transition(AnyTransition.pop)
            }
            if let context {
                Text(verbatim: context.label).foregroundStyle(ink.inkMuted)
                    .transition(AnyTransition.pop)
            }
            if plan.fast {
                Image(icon: .bolt.fill).font(scaled: 9, weight: .bold).foregroundStyle(ink.accent)
                    .transition(AnyTransition.pop)
            }
        } action: {
            toggle(.model)
        }
        .kodosiPopover(isPresented: presented(.model), alignment: .leading) {
            LauncherModelMenu(
                plan: plan, fast: info.fast, loading: launcher.loadingModels.contains(info.agent),
                pick: pick, choose: choosePick, close: closeMenu,
            )
            .task { await launcher.loadModels(info.agent, ask: true) }
        }
    }
}
