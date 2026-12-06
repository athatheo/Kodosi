import AppKit
import KodosiBridge
import KodosiDesign
import SwiftUI

struct DosiSettingsView: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    @State private var instructions: DosiInstructions?
    @State private var draft = ""
    @State private var saving = false
    @State private var renewing = false
    @State private var editing = false
    @State private var user: DosiInstructions?
    @State private var userDraft = ""
    @State private var savingUser = false
    @State private var editingUser = false
    @State private var message: String?
    @State private var saves = 0
    @State private var saved = false
    @State private var limit = ""
    @State private var memoryMessage: String?

    private var choice: AgentChoice {
        deps.dosi.snapshot?.setup ?? AgentChoice()
    }

    private var installed: [DosiAgent] {
        deps.dosi.snapshot?.agents.filter(\.installed) ?? []
    }

    private var agent: String? {
        choice.agent ?? installed.first?.agent
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 22) {
            HStack(spacing: 14) {
                DosiFace(mood: deps.workbench.dosiOn ? deps.dosi.mood() : .off, size: 52)
                VStack(alignment: .leading, spacing: 4) {
                    Text(verbatim: "Dosi").appTextStyle(.title).foregroundStyle(theme.colors.ink)
                    Text("Your personal assistant in Kodosi").appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
                }
                Spacer()
                if deps.workbench.dosiOn, installed.count > 1, let agent {
                    SegmentedPill(selection: Binding(get: { agent }, set: { choose(.tab($0)) }),
                                  options: installed.map { SegmentOption(value: $0.agent, title: AgentKind(program: $0.agent).label) },
                                  compact: true, identifier: "settings.dosi.agent")
                }
            }
            ListGroup {
                Toggle(isOn: Binding(get: { deps.workbench.dosiOn }, set: turn)) {
                    HStack(spacing: 12) {
                        IconTile(symbol: .dosi, tint: TileTint.orange, size: 28)
                        VStack(alignment: .leading, spacing: 2) {
                            Text("Use Dosi")
                            Text("On this computer").appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
                        }
                    }
                }
                .padding(.horizontal, 14).frame(minHeight: 52)
                .accessibilityIdentifier("settings.dosi.on")
            }
            if deps.workbench.dosiOn {
                details
            }
        }
        .animation(theme.motion.spring, value: deps.workbench.dosiOn)
        .confirmationDialog("Start a new chat?", isPresented: $renewing, titleVisibility: .visible) {
            Button("Start new chat", role: .destructive) { deps.renewDosi() }
            Button("Cancel", role: .cancel) {}
        } message: { Text("Dosi forgets this chat, here and on your other computers.") }
        .task { await deps.launcher.refresh() }
        .task(id: agent) {
            if let agent {
                await deps.launcher.loadModels(agent)
            }
        }
        .task(id: "\(deps.accountEpoch):\(deps.dosi.snapshot?.instructionsEdited ?? false)") { await loadInstructions() }
        .task(id: "\(deps.accountEpoch):\(deps.dosi.snapshot?.userEdited ?? false)") { await loadUser() }
        .task(id: saves) {
            guard saves > 0 else { return }
            withAnimation(theme.motion.snappy) { saved = true }
            try? await Task.sleep(for: .seconds(2))
            if !Task.isCancelled {
                withAnimation(theme.motion.fade) { saved = false }
            }
        }
    }

    @ContentBuilder
    private var details: some View {
        if let agent {
            picks(agent)
        } else {
            ListGroup(footer: "Dosi runs on Claude Code or Codex. Install one, then come back.") {
                ForEach(deps.launcher.catalog?.agents.filter(\.dosi) ?? []) { info in
                    ListRow(title: info.kind.label, subtitle: info.install, monoSubtitle: true) {
                        AgentMark(kind: info.kind, size: 28, activity: .asleep)
                    } trailing: {
                        Button("Copy") { deps.copyText(info.install) }.buttonStyle(.kodosi(.secondary, size: .small))
                    }
                }
            }
        }
        instructionsGroup
        userGroup
        memoryGroup
        ListGroup {
            ListRow(String(localized: "Dosi's folder"), subtitle: deps.dosi.snapshot?.folder, monoSubtitle: true,
                    symbol: .folder, tint: TileTint.amber)
            {
                Button("Show in Finder") {
                    if let folder = deps.dosi.snapshot?.folder {
                        NSWorkspace.shared.selectFile(nil, inFileViewerRootedAtPath: folder)
                    }
                }
                .buttonStyle(.kodosi(.secondary, size: .small)).accessibilityIdentifier("settings.dosi.folder")
            }
            ListRow(String(localized: "Chat"), subtitle: conversationLine, symbol: .chat,
                    tint: TileTint.orange)
            {
                Button("New chat") { renewing = true }
                    .buttonStyle(.kodosi(.secondary, size: .small)).disabled(deps.dosi.items.isEmpty)
                    .accessibilityIdentifier("settings.dosi.renew")
            }
            ListRow(String(localized: "Full access"), subtitle: String(localized: "Dosi uses all its agent's tools without asking."),
                    symbol: .shieldCheck, tint: TileTint.green)
        }
        if let message {
            ErrorNote(message: message)
        }
    }

    private func turn(_ on: Bool) {
        deps.workbench.dosiOn = on
        deps.dosi.use(on)
    }

    private var conversationLine: String {
        let place = deps.dosi.snapshot?.shared == true
            ? String(localized: "on all your computers") : String(localized: "on this computer")
        guard let started = deps.dosi.snapshot?.conversation?.started else { return place }
        return String(localized: "Started \(started.formatted(date: .abbreviated, time: .shortened)), \(place)")
    }

    private func picks(_ agent: String) -> some View {
        let info = deps.launcher.agent(agent)
        let models = deps.launcher.models[agent]
        let setup = choice.pick(agent)
        let efforts = models?.efforts(for: setup.model) ?? []
        return VStack(alignment: .leading, spacing: 8) {
            ListGroup {
                ListRow(title: info?.kind.label ?? AgentKind(program: agent).label, subtitle: String(localized: "Account")) {
                    AgentMark(kind: AgentKind(program: agent), size: 28, activity: .awake)
                } trailing: {
                    MenuPicker(title: "Account", selection: Binding(get: { setup.account }, set: { pick(account: $0) }),
                               values: [nil] + (info?.accounts.map(\.name) ?? []).filter { $0 != "default" },
                               label: { name in
                                   name.flatMap { name in info?.accounts.first { $0.name == name }?.title(program: info?.program ?? agent) }
                                       ?? String(localized: "Default")
                               }, identifier: "settings.dosi.account")
                }
                ListRow(String(localized: "Model"), symbol: .agent, tint: TileTint.purple) {
                    MenuPicker(title: "Model", selection: Binding(get: { setup.model }, set: { pick(model: $0) }),
                               values: [nil] + (models?.models.map(\.id) ?? []),
                               label: { id in
                                   id.flatMap { id in models?.models.first { $0.id == id }?.label } ?? String(localized: "The agent's choice")
                               }, identifier: "settings.dosi.model")
                }
                if !efforts.isEmpty {
                    ListRow(String(localized: "Effort"), symbol: .gauge, tint: TileTint.teal) {
                        MenuPicker(title: "Effort", selection: Binding(get: { setup.effort }, set: { pick(effort: $0) }),
                                   values: [nil] + efforts.map(\.id),
                                   label: { id in
                                       id.flatMap { id in efforts.first { $0.id == id }?.label } ?? String(localized: "The agent's choice")
                                   }, identifier: "settings.dosi.effort")
                    }
                }
            }
            HStack(spacing: 6) {
                Text("Dosi uses these from your next message.")
                Spacer(minLength: 8)
                if saved {
                    Label("Saved", icon: .check).foregroundStyle(theme.colors.ready)
                        .transition(AnyTransition.pop)
                        .accessibilityIdentifier("settings.dosi.saved")
                }
            }
            .appTextStyle(.caption).fontWeight(.regular).foregroundStyle(theme.colors.inkFaint)
            .padding(.horizontal, 4)
        }
    }

    private var instructionsGroup: some View {
        let changed = instructions.map { draft != $0.text } ?? false
        return VStack(alignment: .leading, spacing: 8) {
            ListGroup(footer: editing ? "Saved in SOUL.md and synced across your computers." : nil) {
                ListRow(String(localized: "Instructions"),
                        subtitle: instructions?.edited == true ? String(localized: "Yours") : String(localized: "Standard"),
                        symbol: .agent, tint: TileTint.teal)
                {
                    HStack(spacing: 6) {
                        if editing, instructions?.edited == true {
                            Button("Use the standard ones") { save(nil) }
                                .buttonStyle(.kodosi(.ghost, size: .small)).disabled(saving)
                                .accessibilityIdentifier("settings.dosi.instructions.reset")
                        }
                        if editing, changed {
                            Button("Save") { save(draft) }
                                .buttonStyle(.kodosi(.primary, size: .small)).disabled(saving)
                                .accessibilityIdentifier("settings.dosi.instructions.save")
                                .transition(AnyTransition.pop)
                        } else {
                            Button(editing ? "Done" : "Edit") {
                                editing.toggle()
                                if editing {
                                    Task { await loadInstructions() }
                                }
                            }
                            .buttonStyle(.kodosi(.secondary, size: .small)).disabled(instructions == nil)
                            .accessibilityIdentifier("settings.dosi.instructions.edit")
                        }
                    }
                }
            }
            if editing {
                TextEditor(text: $draft)
                    .font(scaled: 12, design: .monospaced).foregroundStyle(theme.colors.ink)
                    .scrollContentBackground(.hidden)
                    .frame(minHeight: 240, maxHeight: 420)
                    .padding(10)
                    .well(Radius.lg)
                    .accessibilityIdentifier("settings.dosi.instructions")
                    .transition(AnyTransition.unfold)
            }
        }
        .animation(theme.motion.snappy, value: changed)
        .animation(theme.motion.spring, value: editing)
    }

    private var userGroup: some View {
        let changed = user.map { userDraft != $0.text } ?? false
        return VStack(alignment: .leading, spacing: 8) {
            ListGroup(footer: editingUser ? "Saved in USER.md and synced across your computers." : nil) {
                ListRow(String(localized: "About you"),
                        subtitle: user?.edited == true ? String(localized: "Yours") : String(localized: "Empty"),
                        symbol: .doc, tint: TileTint.blue)
                {
                    HStack(spacing: 6) {
                        if editingUser, user?.edited == true {
                            Button("Clear") { saveUser(nil) }
                                .buttonStyle(.kodosi(.ghost, size: .small)).disabled(savingUser)
                                .accessibilityIdentifier("settings.dosi.user.reset")
                        }
                        if editingUser, changed {
                            Button("Save") { saveUser(userDraft) }
                                .buttonStyle(.kodosi(.primary, size: .small)).disabled(savingUser)
                                .accessibilityIdentifier("settings.dosi.user.save")
                                .transition(AnyTransition.pop)
                        } else {
                            Button(editingUser ? "Done" : "Edit") {
                                editingUser.toggle()
                                if editingUser {
                                    Task { await loadUser() }
                                }
                            }
                            .buttonStyle(.kodosi(.secondary, size: .small)).disabled(user == nil)
                            .accessibilityIdentifier("settings.dosi.user.edit")
                        }
                    }
                }
            }
            if editingUser {
                TextEditor(text: $userDraft)
                    .font(scaled: 12, design: .monospaced).foregroundStyle(theme.colors.ink)
                    .scrollContentBackground(.hidden)
                    .frame(minHeight: 180, maxHeight: 360)
                    .padding(10)
                    .well(Radius.lg)
                    .accessibilityIdentifier("settings.dosi.user")
                    .transition(AnyTransition.unfold)
            }
        }
        .animation(theme.motion.snappy, value: changed)
        .animation(theme.motion.spring, value: editingUser)
    }

    private var memoryGroup: some View {
        let lines = deps.dosi.snapshot?.memory ?? []
        return VStack(alignment: .leading, spacing: 8) {
            memoryLines(lines)
            if let memoryMessage {
                ErrorNote(message: memoryMessage)
            }
        }
    }

    private func memoryLines(_ lines: [DosiMemoryLine]) -> some View {
        ListGroup(footer: "Dosi reads these lines in every conversation, on all your computers.") {
            ListRow(String(localized: "Memory"),
                    subtitle: lines.isEmpty ? String(localized: "Dosi keeps nothing about you yet.") : nil,
                    symbol: .pin, tint: TileTint.purple)
            ForEach(lines) { line in
                HStack(spacing: 12) {
                    Image(icon: line.limit ? .shieldCheck : .pin).font(scaled: 12, weight: .semibold)
                        .foregroundStyle(line.limit ? theme.colors.ready : theme.colors.inkFaint)
                        .frame(width: 28)
                        .accessibilityLabel(line.limit ? Text("Limit") : Text(verbatim: ""))
                    Text(verbatim: line.text).appTextStyle(.callout).foregroundStyle(theme.colors.ink)
                        .textSelection(.enabled).fixedSize(horizontal: false, vertical: true)
                        .frame(maxWidth: .infinity, alignment: .leading)
                    IconButton(title: "Remove", symbol: .minusCircle,
                               identifier: "settings.dosi.memory.remove.\(AccessibilityIdentifier.token(line.id))")
                    {
                        change { try await deps.dosi.forget(line) }
                    }
                }
                .padding(.horizontal, 14).padding(.vertical, 8)
                .accessibilityIdentifier("settings.dosi.memory.\(AccessibilityIdentifier.token(line.id))")
            }
            HStack(spacing: 12) {
                Image(icon: .shieldCheck).font(scaled: 12, weight: .semibold).foregroundStyle(theme.colors.inkFaint)
                    .frame(width: 28).accessibilityHidden(true)
                TextField("A limit for Dosi, in your own words", text: $limit)
                    .textFieldStyle(.plain).appTextStyle(.callout).onSubmit(addLimit)
                    .accessibilityIdentifier("settings.dosi.memory.limit")
                Button("Add", action: addLimit)
                    .buttonStyle(.kodosi(.secondary, size: .small))
                    .disabled(limit.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                    .accessibilityIdentifier("settings.dosi.memory.add")
            }
            .padding(.horizontal, 14).frame(minHeight: 46)
        }
    }

    private func addLimit() {
        let text = limit.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty else { return }
        change {
            try await deps.dosi.remember(limit: text)
            limit = ""
        }
    }

    private func change(_ work: @escaping () async throws -> Void) {
        Task {
            do {
                try await work()
                memoryMessage = nil
            } catch { memoryMessage = error.localizedDescription }
        }
    }

    private func loadInstructions() async {
        guard instructions.map({ draft == $0.text }) ?? true else { return }
        do {
            let loaded = try await deps.dosi.instructions()
            instructions = loaded
            draft = loaded.text
        } catch { message = error.localizedDescription }
    }

    private func save(_ text: String?) {
        saving = true
        Task {
            defer { saving = false }
            do {
                let saved = try await deps.dosi.writeInstructions(text)
                instructions = saved
                draft = saved.text
                message = nil
            } catch { message = error.localizedDescription }
        }
    }

    private func loadUser() async {
        guard user.map({ userDraft == $0.text }) ?? true else { return }
        do {
            let loaded = try await deps.dosi.user()
            user = loaded
            userDraft = loaded.text
        } catch { message = error.localizedDescription }
    }

    private func saveUser(_ text: String?) {
        savingUser = true
        Task {
            defer { savingUser = false }
            do {
                let saved = try await deps.dosi.writeUser(text)
                user = saved
                userDraft = saved.text
                message = nil
            } catch { message = error.localizedDescription }
        }
    }

    private func pick(account: String?? = .none, model: String?? = .none, effort: String?? = .none) {
        guard let agent else { return }
        var next = choice.pick(agent)
        if let account {
            next.account = account
        }
        if let model {
            next.model = model
            if let efforts = deps.launcher.models[agent]?.efforts(for: model), !efforts.contains(where: { $0.id == next.effort }) {
                next.effort = nil
            }
        }
        if let effort {
            next.effort = effort
        }
        choose(.pick(next))
    }

    private func choose(_ change: AgentChoiceChange) {
        Task {
            do {
                try await deps.dosi.choose(change)
                message = nil
                saves += 1
            } catch { message = error.localizedDescription }
        }
    }
}
