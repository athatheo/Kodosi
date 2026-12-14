import AppKit
import KodosiBridge
import KodosiDesign
import SwiftUI

struct DosiSettingsView: View {
    private static let maxMemoryLines = 200
    private static let maxMemoryBytes = 12 * 1024
    private static let maxMemoryKB = maxMemoryBytes / 1024

    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    @State private var instructions: DosiInstructions?
    @State private var draft = ""
    @State private var saving = false
    @State private var renewing = false
    @State private var editing = false
    @State private var memory: DosiInstructions?
    @State private var memoryDraft = ""
    @State private var savingMemory = false
    @State private var editingMemory = false
    @State private var message: String?
    @State private var saves = 0
    @State private var saved = false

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
                        .fittingSettingsRow("Agents")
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
            Button("Start new chat", role: .destructive) { deps.dosi.renew() }
            Button("Cancel", role: .cancel) {}
        } message: { Text("Dosi forgets this chat, here and on your other computers.") }
        .task { await deps.launcher.refresh(force: true) }
        .task(id: agent) {
            if let agent {
                await deps.launcher.loadModels(agent)
            }
        }
        .task(id: "\(deps.accountEpoch):\(deps.dosi.snapshot?.instructionsEdited ?? false)") { await loadInstructions() }
        .task(id: "\(deps.accountEpoch):\(deps.dosi.snapshot?.memoryEdited ?? false)") { await loadMemory() }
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
            ListGroup(footer: "Dosi runs on Claude Code, Codex, or Copilot CLI. Install one, then come back.") {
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
                    .transition(.opacity)
            }
        }
        .clipped()
        .animation(theme.motion.snappy, value: changed)
        .animation(theme.motion.fade, value: editing)
    }

    private var memoryGroup: some View {
        let changed = memory.map { memoryDraft != $0.text } ?? false
        let lines = Self.memoryLineCount(memoryDraft)
        let bytes = memoryDraft.utf8.count
        let kb = String(format: "%.1f", Double(bytes) / 1024.0)
        let overLimit = lines > Self.maxMemoryLines || bytes > Self.maxMemoryBytes
        return VStack(alignment: .leading, spacing: 8) {
            ListGroup(footer: editingMemory ? "Saved in MEMORY.md and synced across your computers." : nil) {
                ListRow(String(localized: "Memory"),
                        subtitle: memory?.edited == true ? String(localized: "Yours") : String(localized: "Empty"),
                        symbol: .pin, tint: TileTint.purple)
                {
                    HStack(spacing: 6) {
                        if editingMemory, memory?.edited == true {
                            Button("Clear") { saveMemory(nil) }
                                .buttonStyle(.kodosi(.ghost, size: .small)).disabled(savingMemory)
                                .accessibilityIdentifier("settings.dosi.memory.reset")
                        }
                        if editingMemory, changed {
                            Button("Save") { saveMemory(memoryDraft) }
                                .buttonStyle(.kodosi(.primary, size: .small)).disabled(savingMemory || overLimit)
                                .accessibilityIdentifier("settings.dosi.memory.save")
                                .transition(AnyTransition.pop)
                        } else {
                            Button(editingMemory ? "Done" : "Edit") {
                                editingMemory.toggle()
                                if editingMemory {
                                    Task { await loadMemory() }
                                }
                            }
                            .buttonStyle(.kodosi(.secondary, size: .small)).disabled(memory == nil)
                            .accessibilityIdentifier("settings.dosi.memory.edit")
                        }
                    }
                }
            }
            if editingMemory {
                VStack(alignment: .leading, spacing: 8) {
                    TextEditor(text: $memoryDraft)
                        .font(scaled: 12, design: .monospaced).foregroundStyle(theme.colors.ink)
                        .scrollContentBackground(.hidden)
                        .frame(minHeight: 180, maxHeight: 360)
                        .padding(10)
                        .well(Radius.lg)
                        .accessibilityIdentifier("settings.dosi.memory")
                    Text("\(lines)/\(Self.maxMemoryLines) lines · \(kb)/\(Self.maxMemoryKB) KB")
                        .appTextStyle(.caption).monospacedDigit()
                        .foregroundStyle(overLimit ? theme.colors.danger : theme.colors.inkFaint)
                        .padding(.horizontal, 4)
                        .accessibilityIdentifier("settings.dosi.memory.usage")
                }
                .transition(.opacity)
            }
        }
        .clipped()
        .animation(theme.motion.snappy, value: changed)
        .animation(theme.motion.fade, value: editingMemory)
    }

    private static func memoryLineCount(_ text: String) -> Int {
        var bytes = text.utf8[...]
        while let last = bytes.last, last == 0x0A || last == 0x0D {
            bytes = bytes.dropLast()
        }
        guard !bytes.isEmpty else { return 0 }
        var lines = 1
        var previous: UInt8 = 0
        for byte in bytes {
            if byte == 0x0A {
                lines += 1
            } else if byte == 0x0D {
                lines += 1
            } else if previous == 0x0D {
                // standalone CR already counted above
            }
            if byte == 0x0A, previous == 0x0D {
                lines -= 1
            }
            previous = byte
        }
        return lines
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

    private func loadMemory() async {
        guard memory.map({ memoryDraft == $0.text }) ?? true else { return }
        do {
            let loaded = try await deps.dosi.memory()
            memory = loaded
            memoryDraft = loaded.text
        } catch { message = error.localizedDescription }
    }

    private func saveMemory(_ text: String?) {
        savingMemory = true
        Task {
            defer { savingMemory = false }
            do {
                let saved = try await deps.dosi.writeMemory(text)
                memory = saved
                memoryDraft = saved.text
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
