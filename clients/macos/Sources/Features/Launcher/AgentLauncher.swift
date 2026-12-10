import KodosiBridge
import KodosiDesign
import SwiftUI

struct AgentLauncher: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    var projectId: String?
    var defaultFolder: String?
    var centered = false
    var focus = 0
    var started: () -> Void = {}
    var close: (() -> Void)?
    @State private var showsAll = false
    @State private var menu: LauncherMenu?
    @State private var adding = false
    @State private var saving = false
    @State private var addError: String?
    @State private var starting = false
    @State private var startingChat: Bool?
    @FocusState private var focusedStart: Bool?
    @State private var asking = false
    @State private var error: String?
    @State private var focusRequest = 1

    private static let bandHeight: CGFloat = 42
    private static let width: CGFloat = 620

    private var computer: String? {
        guard let wanted = deps.settings.lastComputer,
              deps.account.computers.contains(where: { $0.deviceId == wanted })
        else { return nil }
        return wanted
    }

    private var asleep: [MyDeviceEntry] {
        deps.power.asleep(among: deps.account.devices)
    }

    private var computerName: String {
        deps.account.computers.first { $0.deviceId == computer }.map(deps.deviceLabels.device) ?? String(localized: "This Mac")
    }

    private var launcher: LauncherState {
        deps.launcher(for: computer)
    }

    private var draft: LauncherDraft {
        deps.workbench.launcherDraft
    }

    private var folder: String? {
        draft.folder ?? defaultFolder
    }

    private var ink: AppTheme.Colors {
        AppTheme(look: deps.terminalLook).colors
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
        guard let info else { return choice.agent == nil }
        return !info.installed || plan.start != nil
    }

    private var hint: String {
        info == nil ? String(localized: "Type a command") : String(localized: "Type a task")
    }

    private var projectName: String? {
        projectId.flatMap { id in deps.projects.entries.first { $0.id == id }?.name }
    }

    private var tabItems: [AgentTabs.Item] {
        let agents = launcher.catalog?.agents ?? []
        let shown = agents.filter { $0.installed || showsAll || $0.agent == choice.agent }
        return [AgentTabs.Item(id: "shell", kind: .shell, installed: true)]
            + shown.map { AgentTabs.Item(id: $0.agent, kind: $0.kind, installed: $0.installed) }
    }

    var body: some View {
        VStack(alignment: centered ? .center : .leading, spacing: 14) {
            card
            if let error {
                ErrorNote(message: error).frame(maxWidth: 520).transition(.opacity)
            }
        }
        .animation(theme.motion.spring, value: choice)
        .animation(theme.motion.spring, value: launcher.catalog)
        .animation(theme.motion.spring, value: launcher.usageRead)
        .animation(theme.motion.spring, value: launcher.loadingUsage)
        .task(id: computer ?? "") {
            await launcher.refresh()
            _ = try? await launcher.folders()
        }
        .onChange(of: computer) { closeMenu() }
        .task(id: [computer ?? ""] + launcher.usageAccounts.map { AccountUsage.key($0.info.agent, $0.account.name) }) {
            await launcher.refreshUsage()
        }
        .task(id: "\(computer ?? "")|\(choice.agent ?? "")|\(info?.installed == true)") {
            if let agent = choice.agent {
                await launcher.loadModels(agent)
            }
        }
    }

    private var card: some View {
        let shape = RoundedRectangle(cornerRadius: Radius.lg, style: .continuous)
        return terminal
            .frame(width: Self.width)
            .clipShape(shape)
            .background {
                shape.fill(ink.terminal)
                    .shadow(color: theme.colors.shadow.opacity(theme.isDark ? 0.5 : 0.16), radius: 12, x: 3, y: 7)
            }
            .overlay { shape.strokeBorder(theme.colors.hairline.opacity(theme.isDark ? 0.7 : 0.9), lineWidth: 0.5).allowsHitTesting(false) }
            .accessibilityElement(children: .contain)
            .accessibilityIdentifier("launcher.preview")
    }

    private var terminal: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(alignment: .bottom, spacing: 8) {
                AgentTabs(
                    items: tabItems, selection: choice.agent ?? "shell",
                    hidden: (launcher.catalog?.agents ?? []).count { !$0.installed && $0.agent != choice.agent },
                    showsAll: $showsAll,
                ) { id in
                    choose(.tab(id == "shell" ? nil : id))
                    closeMenu()
                }
                Spacer(minLength: 8)
                if computer == nil {
                    IconButton(
                        title: "Resume a conversation", symbol: .history, identifier: "launcher.resume", size: 26,
                    ) {
                        deps.workbench.launcher = nil
                        deps.workbench.showsHistory = true
                    }
                    .padding(.bottom, 6)
                    .transition(.opacity)
                }
                place
                if let close {
                    IconButton(title: "Close", symbol: .close, identifier: "launcher.close", size: 26, action: close)
                        .padding(.bottom, 6)
                }
            }
            .padding(.horizontal, 10)
            .frame(maxWidth: .infinity, minHeight: Self.bandHeight, maxHeight: Self.bandHeight, alignment: .bottomLeading)
            .background(ink.band)
            .animation(theme.motion.fade, value: computer == nil)
            VStack(alignment: .leading, spacing: 10) {
                LauncherCommandLine(
                    info: info, prompt: Bindable(deps.workbench).launcherDraft.prompt, hint: hint, focus: focus + focusRequest,
                    submit: start,
                )
                .frame(maxWidth: .infinity, minHeight: centered ? 60 : 44, alignment: .topLeading)
                foot
            }
            .padding(.horizontal, 16).padding(.top, 14).padding(.bottom, 12)
            .background(ink.terminal)
            .contentShape(Rectangle())
            .onTapGesture { focusRequest += 1 }
        }
        .terminalScope(deps.terminalLook)
    }

    private var foot: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(alignment: .bottom, spacing: 10) {
                FlowLayout(spacing: 6) {
                    folderKey
                    if let info, info.installed {
                        if info.accounts.count > 1 || info.addsAccounts {
                            accountKey(info).transition(AnyTransition.pop)
                        }
                        if plan.listsModels || !plan.efforts.isEmpty || info.fast {
                            modelKey(info).transition(AnyTransition.pop)
                        }
                        if info.permissions.count > 1 || !info.outputs.isEmpty || info.chat {
                            modesKey(info).transition(AnyTransition.pop)
                        }
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                startKeys.fixedSize()
            }
            if plan.offersBothViews {
                Text("Terminal and chat use separate conversations.")
                    .appTextStyle(.footnote).foregroundStyle(ink.inkMuted)
                    .fixedSize(horizontal: false, vertical: true)
                    .accessibilityIdentifier("launcher.start.note")
            }
        }
    }

    private var place: some View {
        HStack(spacing: 5) {
            if deps.account.computers.isEmpty, asleep.isEmpty {
                Image(icon: .computerMac)
                Text("This Mac")
            } else {
                computerKey
            }
            if !deps.account.online, deps.account.hasOtherDevices {
                Text(verbatim: "·")
                Text("Offline").foregroundStyle(ink.caution)
                    .accessibilityIdentifier("launcher.offline")
                Button("Try again") { deps.account.retryConnection() }
                    .buttonStyle(.kodosi(.ghost, size: .small))
                    .accessibilityIdentifier("launcher.offline.retry")
            }
            if let projectName {
                Text(verbatim: "·")
                ProjectSigil(key: projectId ?? "", size: 13)
                Text(projectName).lineLimit(1)
            }
        }
        .appTextStyle(.footnote).foregroundStyle(ink.inkMuted)
        .padding(.bottom, deps.account.computers.isEmpty && asleep.isEmpty ? 11 : 6)
    }

    private var computerKey: some View {
        ComputerKey(name: computerName, system: computer == nil ? .mac : deps.power.system(of: computer), open: menu == .computer) {
            toggle(.computer)
        }
        .kodosiPopover(isPresented: presented(.computer), alignment: .trailing) {
            PickerList(
                rows: LauncherMenu.computers(deps.account.computers, asleep: asleep, power: deps.power.computers, current: computer, labels: deps.deviceLabels),
                identifier: "launcher.list.computer", width: 250, pick: pick, close: closeMenu,
            )
            .truncationMode(.middle)
        }
    }

    @ContentBuilder
    private var folderKey: some View {
        if let computer {
            let places = launcher.places
            PickerKey(
                title: directory.map { places?.name(of: $0) ?? HostPath.folderName($0) } ?? "~",
                open: menu == .folder, identifier: "launcher.folder",
                label: String(localized: "Folder"), help: directory.map { places?.shown($0) ?? $0 },
            ) {
                Image(icon: .folder.fill).font(scaled: 10, weight: .semibold).foregroundStyle(TileTint.teal)
            } action: {
                toggle(.folder)
            }
            .kodosiPopover(isPresented: presented(.folder), alignment: .leading) {
                RemoteFolders(launcher: launcher, computer: computerName, current: directory) { path in
                    deps.workbench.launcherDraft.remoteFolders[computer] = path
                    closeMenu()
                } close: {
                    closeMenu()
                }
            }
        } else {
            PickerKey(
                title: directory.map(folderName) ?? "~", open: menu == .folder, identifier: "launcher.folder",
                label: String(localized: "Folder"), help: directory.map(tilde),
            ) {
                Image(icon: .folder.fill).font(scaled: 10, weight: .semibold).foregroundStyle(TileTint.teal)
            } action: {
                toggle(.folder)
            }
            .kodosiPopover(isPresented: presented(.folder), alignment: .leading) {
                PickerList(
                    rows: LauncherMenu.folder.rows(
                        plan, recents: recentFolders(deps, chosen: folder, saved: launcher.places?.recent ?? []),
                        directory: directory, loading: false,
                    ),
                    identifier: "launcher.list.folder", width: 300, pick: pick, close: closeMenu,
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
            addError = nil
        }
        focusRequest += 1
    }

    private func pick(_ id: String) {
        guard let menu else { return }
        switch menu.pick(id) {
        case let .computer(id):
            deps.settings.lastComputer = id
            deps.settings.save()
        case let .wake(id):
            deps.power.wake(id)
            return
        case let .folder(path):
            deps.workbench.launcherDraft.folder = path
        case .anotherFolder:
            closeMenu()
            let directory = directory
            Task {
                if let selected = await pickWorkingDirectory(initialDirectory: directory) {
                    deps.workbench.launcherDraft.folder = selected
                }
            }
            return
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
        case let .chat(chat):
            choosePick { $0.chat = chat }
            return
        }
        closeMenu()
    }

    private func add(_ name: String, to info: AgentInfo) {
        guard !saving else { return }
        saving = true
        addError = nil
        Task {
            defer { saving = false }
            do {
                let account = try await launcher.addAccount(info.agent, name: name)
                choosePick { $0.account = account.name }
                closeMenu()
            } catch {
                withAnimation(theme.motion.fade) { addError = error.localizedDescription }
            }
        }
    }

    private var startKeys: some View {
        HStack(spacing: 8) {
            if plan.offersBothViews {
                startKey(chat: false)
                startKey(chat: true)
            } else {
                Button(action: start) {
                    HStack(spacing: 8) {
                        Text(startTitle)
                        Image(icon: .return).font(scaled: 11, weight: .bold).opacity(0.6)
                    }
                    .shimmer(starting)
                }
                .buttonStyle(.kodosi(.primary))
                .keyboardShortcut(.defaultAction)
                .disabled(starting || !ready)
                .accessibilityIdentifier("launcher.start")
                .kodosiPopover(isPresented: $asking, alignment: .trailing) {
                    if info != nil {
                        ViewQuestion(chat: plan.chat, answer: answer)
                    }
                }
                .onChange(of: asking) { _, asking in
                    if !asking {
                        focusRequest += 1
                    }
                }
            }
        }
    }

    private func startKey(chat: Bool) -> some View {
        let saved = chat == plan.chat
        return Button { start(chat: chat) } label: {
            HStack(spacing: 8) {
                chat ? Text("Start in chat") : Text("Start in terminal")
                if saved {
                    Image(icon: .return).font(scaled: 11, weight: .bold).opacity(focusedStart == !chat ? 0 : 0.6)
                }
            }
            .shimmer(starting && startingChat == chat)
        }
        .buttonStyle(.kodosi(saved ? .primary : .secondary))
        .keyboardShortcut(saved ? .defaultAction : nil)
        .focused($focusedStart, equals: chat)
        .onKeyPress(.return, phases: .down) { _ in
            start(chat: chat)
            return .handled
        }
        .disabled(starting || !ready)
        .accessibilityIdentifier(chat ? "launcher.start.chat" : "launcher.start.terminal")
    }

    private var startTitle: LocalizedStringKey {
        guard let info else { return "Open a terminal" }
        return info.installed ? "Start \(info.kind.label)" : "Install \(info.kind.label)"
    }

    private func choose(_ change: AgentChoiceChange) {
        launcher.choose(change)
        focusRequest += 1
    }

    private func choosePick(_ change: (inout AgentPick) -> Void) {
        guard var pick = plan.shown else { return }
        change(&pick)
        choose(.pick(pick))
    }

    private func start() {
        guard !starting, ready else { return }
        if plan.offersBothViews {
            start(chat: plan.chat)
        } else if plan.asksView {
            asking = true
        } else {
            launch(plan.start)
        }
    }

    private func start(chat: Bool) {
        guard !starting, ready else { return }
        launch(launcher.answerView(chat: chat, always: false, for: plan))
    }

    private func answer(chat: Bool, always: Bool) {
        guard asking else { return }
        asking = false
        guard !starting, ready else { return }
        launch(launcher.answerView(chat: chat, always: always, for: plan))
    }

    private func launch(_ agent: AgentStart?) {
        let words = draft.prompt.trimmingCharacters(in: .whitespacesAndNewlines)
        let installed = info?.installed == true
        let command: String? = if let info {
            info.installed ? nil : info.install
        } else {
            words.isEmpty ? nil : words
        }
        let first = installed && !words.isEmpty ? words : nil
        starting = true
        startingChat = agent?.chat
        error = nil
        let (directory, computer, launcher) = (directory, computer, launcher)
        Task {
            defer { starting = false }
            do {
                try await deps.createSession(
                    directory: directory, computer: computer, projectId: projectId,
                    command: command, agent: agent, prompt: first,
                )
                deps.workbench.launcherDraft = LauncherDraft()
                started()
            } catch RuntimeError.refused {
            } catch {
                withAnimation(theme.motion.fade) { self.error = error.localizedDescription }
                await launcher.refresh(force: true)
            }
        }
    }
}

private extension AgentLauncher {
    func accountKey(_ info: AgentInfo) -> some View {
        let account = plan.account
        let title = account?.title(program: info.program) ?? ""
        let usage = plan.usage(of: account)
        let loading = plan.loadsUsage(of: account)
        let help = [account?.identity, usage?.spoken].compactMap(\.self).joined(separator: "\n")
        return PickerKey(
            title: title, open: menu == .account, identifier: "launcher.account",
            label: String(localized: "Account"), help: help.isEmpty ? nil : help,
        ) {
            AccountMark(
                initial: String(title.prefix(1)), key: account?.signIn ?? "", signedIn: account?.identity != nil,
                size: usage == nil && !loading ? 16 : 20, usage: usage, loading: loading,
                tint: info.kind.tint(account: info.accounts.firstIndex { $0.name == account?.name }),
            )
        } action: {
            toggle(.account)
        }
        .kodosiPopover(isPresented: presented(.account), alignment: .leading) {
            if adding {
                NewAccountForm(
                    agent: info.kind.label, folder: info.accounts.first?.folder ?? "~/.\(info.program)", error: addError, saving: saving,
                ) { add($0, to: info) }
            } else {
                PickerList(
                    rows: LauncherMenu.account.rows(plan, recents: [], directory: directory, loading: false),
                    identifier: "launcher.list.account", width: 330, pick: pick, close: closeMenu,
                )
            }
        }
    }

    func modesKey(_ info: AgentInfo) -> some View {
        let permissions = plan.permissions
        let output = info.outputs.isEmpty ? info.defaultOutput : plan.output
        let chat = plan.chat && !info.ownChat
        let shown = (plan.outputs.isEmpty ? [] : [output.label]) + (chat ? [SessionFace.chat.label] : [])
        let chosen = ([permissions.label] + shown).joined(separator: " · ")
        return PickerKey(
            title: String(localized: "More"),
            quiet: permissions == info.defaultPermissions && output == info.defaultOutput && !chat,
            open: menu == .modes, identifier: "launcher.modes", label: String(localized: "More"), help: chosen,
        ) {
            Image(icon: .more).font(scaled: 9.5, weight: .bold)
                .foregroundStyle(permissions == .unrestricted ? theme.colors.caution : info.kind.tint)
        } action: {
            toggle(.modes)
        }
        .kodosiPopover(isPresented: presented(.modes), alignment: .leading) {
            LauncherModes(info: info, permissions: permissions, output: output, outputs: plan.outputs, chat: chat, pick: pick)
        }
    }

    func modelKey(_ info: AgentInfo) -> some View {
        let named = plan.model?.label ?? plan.modelId
        let title = named ?? String(localized: "Model")
        let level = plan.efforts.firstIndex { $0.id == plan.effortId }
        let context = plan.context
        return PickerKey(
            title: title, value: [title, level.map { plan.efforts[$0].label }, context?.label].compactMap(\.self).joined(separator: ", "),
            quiet: named == nil, loading: plan.models == nil && launcher.loadingModels.contains(info.agent),
            open: menu == .model, identifier: "launcher.model", label: String(localized: "Model and effort"),
        ) {
            Image(icon: .agent).font(scaled: 9, weight: .bold).foregroundStyle(info.kind.tint)
        } accessory: {
            if let level {
                EffortBars(level: level, count: plan.efforts.count, height: 10)
                    .transition(AnyTransition.pop)
            }
            if let context {
                Text(verbatim: context.label).foregroundStyle(theme.colors.inkMuted)
                    .transition(AnyTransition.pop)
            }
            if plan.fast {
                Image(icon: .bolt.fill).font(scaled: 9, weight: .bold).foregroundStyle(info.kind.tint)
                    .transition(AnyTransition.pop)
            }
        } action: {
            toggle(.model)
        }
        .kodosiPopover(isPresented: presented(.model), alignment: .leading) {
            LauncherModelMenu(
                plan: plan, fast: info.fast, directory: directory, loading: launcher.loadingModels.contains(info.agent),
                pick: pick, choose: choosePick, close: closeMenu,
            )
            .task { await launcher.loadModels(info.agent, ask: true) }
        }
    }
}
