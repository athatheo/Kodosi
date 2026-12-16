import AppKit
import KodosiBridge
import KodosiDesign
import KodosiKit
import SwiftUI

struct DosiSettingsView: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    @State private var instructions = DosiDraft()
    @State private var memory = DosiDraft()
    @State private var renewing = false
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
        DosiFileEditor(kind: .instructions, draft: $instructions)
        DosiFileEditor(kind: .memory, draft: $memory)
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

struct DosiDraft {
    struct Request {
        let id = UUID()
        let text: String
        let writing: Bool
    }

    var text = ""
    private(set) var stored: DosiFile?
    private var pending: Request?
    var saving: Bool { pending?.writing == true }
    var changed: Bool { stored.map { text != $0.text } ?? false }

    mutating func begin(writing: Bool) -> Request? {
        guard !saving, writing || !changed else { return nil }
        let request = Request(text: text, writing: writing)
        pending = request
        return request
    }

    mutating func finish(_ request: Request, with file: DosiFile?) -> Bool {
        guard pending?.id == request.id else { return false }
        pending = nil
        if let file {
            stored = file
            if text == request.text { text = file.text }
        }
        return true
    }
}

private struct DosiFileEditor: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    let kind: DosiFile.Kind
    @Binding var draft: DosiDraft
    @State private var editing = false
    @State private var message: String?

    private var memory: Bool { kind == .memory }
    private var identifier: String { "settings.dosi.\(kind.rawValue)" }
    private var footer: LocalizedStringKey {
        memory ? "Saved in MEMORY.md and synced across your computers." : "Saved in SOUL.md and synced across your computers."
    }

    private var usage: kodosi_memory_usage_t? {
        guard editing, memory else { return nil }
        var text = draft.text
        return text.withUTF8 { kodosi_dosi_memory_usage($0.baseAddress, UInt($0.count)) }
    }

    var body: some View {
        let usage = usage
        let edited = draft.stored?.edited == true
        let original = memory ? String(localized: "Empty") : String(localized: "Standard")
        VStack(alignment: .leading, spacing: 8) {
            ListGroup(footer: editing ? footer : nil) {
                ListRow(memory ? String(localized: "Memory") : String(localized: "Instructions"),
                        subtitle: edited ? String(localized: "Yours") : original,
                        symbol: memory ? .pin : .agent, tint: memory ? TileTint.purple : TileTint.teal)
                {
                    HStack(spacing: 6) {
                        if editing, edited {
                            Button(memory ? "Clear" : "Use the standard ones") { save(nil) }
                                .buttonStyle(.kodosi(.ghost, size: .small)).disabled(draft.saving)
                                .accessibilityIdentifier("\(identifier).reset")
                        }
                        if editing, draft.changed {
                            Button("Save") { save(draft.text) }
                                .buttonStyle(.kodosi(.primary, size: .small)).disabled(draft.saving || usage?.valid == false)
                                .accessibilityIdentifier("\(identifier).save")
                                .transition(AnyTransition.pop)
                        } else {
                            Button(editing ? "Done" : "Edit") {
                                editing.toggle()
                                if editing { Task { await load() } }
                            }
                            .buttonStyle(.kodosi(.secondary, size: .small)).disabled(draft.stored == nil)
                            .accessibilityIdentifier("\(identifier).edit")
                        }
                    }
                }
            }
            if editing {
                VStack(alignment: .leading, spacing: 8) {
                    TextEditor(text: $draft.text)
                        .font(scaled: 12, design: .monospaced).foregroundStyle(theme.colors.ink)
                        .scrollContentBackground(.hidden)
                        .frame(minHeight: memory ? 180 : 240, maxHeight: memory ? 360 : 420)
                        .padding(10)
                        .well(Radius.lg)
                        .accessibilityIdentifier(identifier)
                    if let usage {
                        let kb = String(format: "%.1f", Double(draft.text.utf8.count) / 1024)
                        Text("\(Int(usage.lines))/\(Int(usage.max_lines)) lines · \(kb)/\(Int(usage.max_bytes) / 1024) KB")
                            .appTextStyle(.caption).monospacedDigit()
                            .foregroundStyle(usage.valid ? theme.colors.inkFaint : theme.colors.danger)
                            .padding(.horizontal, 4)
                            .accessibilityIdentifier("\(identifier).usage")
                    }
                }
                .transition(.opacity)
            }
            if let message { ErrorNote(message: message) }
        }
        .clipped()
        .animation(theme.motion.snappy, value: draft.changed)
        .animation(theme.motion.fade, value: editing)
        .task(id: memory ? deps.dosi.snapshot?.memoryEdited : deps.dosi.snapshot?.instructionsEdited) { await load() }
    }

    private func load() async {
        guard let request = draft.begin(writing: false) else { return }
        await update(request, account: deps.accountEpoch) { try await deps.dosi.read(kind) }
    }

    private func save(_ text: String?) {
        guard let request = draft.begin(writing: true) else { return }
        let epoch = deps.accountEpoch
        Task {
            await update(request, account: epoch) { try await deps.dosi.write(text, to: kind) }
        }
    }

    private func update(_ request: DosiDraft.Request, account: UInt64, action: () async throws -> DosiFile) async {
        guard account == deps.accountEpoch else { return }
        do {
            let file = try await action()
            guard !Task.isCancelled, account == deps.accountEpoch else { return }
            if draft.finish(request, with: file) { message = nil }
        } catch {
            if !Task.isCancelled, account == deps.accountEpoch, draft.finish(request, with: nil) {
                message = error.localizedDescription
            }
        }
    }
}
