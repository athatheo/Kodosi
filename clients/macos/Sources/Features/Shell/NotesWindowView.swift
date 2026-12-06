import AppKit
import KodosiBridge
import KodosiDesign
import SwiftUI

struct NotesWindowView: View {
    private static let keysHeight: CGFloat = 32
    private static let windowButtonsWidth: CGFloat = 78

    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    @Environment(\.appearsActive) private var appearsActive
    @State private var pinWidth: CGFloat = 0

    var body: some View {
        let pinned = deps.settings.notesKeepOnTop
        ZStack {
            NotesGround()
            VStack(spacing: 0) {
                HStack(spacing: 0) {
                    Color.clear.titleBarGap()
                    NotesPin(pinned: pinned) { deps.settings.notesKeepOnTop.toggle() }
                        .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { pinWidth = $0 }
                        .padding(.trailing, 8)
                }
                .frame(height: Self.keysHeight)
                .overlay {
                    Text("Notes")
                        .appTextStyle(.subhead)
                        .foregroundStyle(appearsActive ? theme.colors.ink : theme.colors.inkFaint)
                        .lineLimit(1)
                        .padding(.horizontal, max(Self.windowButtonsWidth, pinWidth + 16))
                        .allowsHitTesting(false)
                        .accessibilityHidden(true)
                }
                if deps.notes.notebook != nil {
                    NotesView(notes: deps.notes)
                        .onAppear { deps.notes.raise() }
                        .onDisappear { deps.notes.lower() }
                }
            }
            .frame(maxHeight: .infinity, alignment: .top)
            if deps.question == .notes {
                theme.dim
                    .accessibilityHidden(true)
                    .transition(.opacity)
            }
        }
        .ignoresSafeArea()
        .kodosiPopoverLayer()
        .titleBarDrag()
        .frame(minWidth: 360, minHeight: 420)
        .animation(theme.motion.fade, value: deps.question == .notes)
        .sheet(isPresented: Binding(get: { deps.notes.promptToSend != nil }, set: {
            if !$0 {
                deps.notes.promptToSend = nil
            }
        })) {
            if let prompt = deps.notes.promptToSend {
                NotesPromptPicker(prompt: prompt, sessions: deps.listedSessions, canvas: deps.canvas) {
                    deps.notes.promptToSend = nil
                }
            }
        }
        .onChange(of: pinned, initial: true) { _, pinned in
            guard let window = AppWindow.notes.window else { return }
            window.level = pinned ? .floating : .normal
            guard !window.styleMask.contains(.fullScreen) else { return }
            // AppKit lets a window have a full-screen space of its own or join another one, not both.
            if pinned {
                window.collectionBehavior.remove(.fullScreenPrimary)
                window.collectionBehavior.formUnion([.fullScreenAuxiliary, .moveToActiveSpace])
            } else {
                window.collectionBehavior.subtract([.fullScreenAuxiliary, .moveToActiveSpace])
                window.collectionBehavior.insert(.fullScreenPrimary)
            }
        }
    }
}

private struct NotesPromptPicker: View {
    @Environment(\.theme) private var theme
    let prompt: String
    let sessions: [RuntimeSession]
    let canvas: CanvasStore
    let close: () -> Void
    @State private var choice: Recipient?
    @State private var sending = false
    @State private var failure: String?
    @State private var message = UUIDv7.generate()

    private struct Recipient: Hashable {
        let session: String
        let incarnation: String
        let agent: String

        init(_ session: RuntimeSession) {
            self.session = session.id
            incarnation = session.incarnationId
            agent = session.agent.rawValue
        }
    }

    private var agents: [RuntimeSession] {
        sessions.filter { $0.canControl && $0.isOwner && !$0.hidden && !$0.isDosi && $0.agent.isAgent && $0.face != nil }
    }

    private var picked: Recipient? {
        agents.first { Recipient($0) == choice }.map(Recipient.init)
    }

    var body: some View {
        let recipient = picked
        let chat = recipient.map { canvas.chat($0.session) }
        let ready = recipient != nil && chat?.canWrite == true && chat?.facts.agent == recipient?.agent
        VStack(alignment: .leading, spacing: 14) {
            Text(verbatim: prompt).appTextStyle(.body).foregroundStyle(theme.colors.ink).lineLimit(4)
            Picker("Agents", selection: $choice) {
                Text("Choose…").tag(nil as Recipient?)
                ForEach(agents) { session in
                    let name = "\(session.name) · \(session.agent.label) · \(session.hostLabel)"
                    let duplicate = agents.contains {
                        $0.id != session.id && $0.name == session.name && $0.agent == session.agent && $0.hostLabel == session.hostLabel
                    }
                    Text(verbatim: duplicate ? "\(name) · \(session.id.suffix(8))" : name).tag(Optional(Recipient(session)))
                }
            }
            .disabled(sending || agents.isEmpty)
            .accessibilityIdentifier("notes.prompt.recipient")
            if agents.isEmpty {
                Text("No running agents with a chat").appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
            } else if let problem = failure ?? chat?.failure {
                Text(verbatim: problem).appTextStyle(.footnote).foregroundStyle(theme.colors.caution)
            }
            HStack {
                if sending || recipient != nil && !ready && chat?.failure == nil {
                    Spinner(size: 12)
                }
                Spacer()
                Button("Cancel", action: close).keyboardShortcut(.cancelAction).disabled(sending)
                Button("Send") {
                    guard !sending, ready, let recipient, recipient == picked, let chat else { return }
                    sending = true
                    failure = nil
                    Task {
                        defer { sending = false }
                        do {
                            try await chat.sendPrompt(prompt, id: message, to: recipient.agent, incarnation: recipient.incarnation)
                            close()
                        } catch { failure = error.localizedDescription }
                    }
                }
                .disabled(sending || !ready)
                .keyboardShortcut(.defaultAction)
                .accessibilityIdentifier("notes.prompt.send")
            }
        }
        .padding(20).frame(minWidth: 310, idealWidth: 360)
        .interactiveDismissDisabled(sending)
        .task(id: recipient) {
            failure = nil
            if recipient == nil {
                choice = nil
            }
            await chat?.watch()
        }
    }
}

private struct NotesPin: View {
    @Environment(\.theme) private var theme
    let pinned: Bool
    let toggle: () -> Void

    var body: some View {
        ZStack(alignment: .trailing) {
            if pinned {
                Button(action: toggle) {
                    Label("On top", icon: .pin.fill).labelStyle(.titleAndIcon)
                }
                .buttonStyle(.kodosi(.tinted, size: .small))
                .tip("Keep on top")
                .accessibilityLabel(Text("Keep on top"))
                .accessibilityAddTraits([.isToggle, .isSelected])
                .accessibilityIdentifier("notes.pin")
                .transition(.opacity)
            } else {
                IconButton(title: "Keep on top", symbol: .pin, identifier: "notes.pin", action: toggle)
                    .accessibilityAddTraits(.isToggle)
                    .transition(.opacity)
            }
        }
        .animation(theme.motion.fade, value: pinned)
    }
}
