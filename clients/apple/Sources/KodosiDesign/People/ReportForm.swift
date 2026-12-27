import KodosiBridge
import SwiftUI

public struct ReportAction {
    private let present: @MainActor (ReportTarget, String) -> Void

    public init(_ present: @escaping @MainActor (ReportTarget, String) -> Void) {
        self.present = present
    }

    @MainActor public func callAsFunction(_ target: ReportTarget, _ excerpt: String) {
        present(target, excerpt)
    }
}

public extension EnvironmentValues {
    @Entry var reportContent = ReportAction { _, _ in }
}

public struct ReportForm: View {
    @Environment(\.theme) private var theme
    @Environment(AccountStore.self) private var account
    @State private var note = ""
    @State private var sending = Attempt()
    @State private var reportId = UUIDv7.generate()
    @FocusState private var writing: Bool
    let target: ReportTarget
    let excerpt: String
    let send: (String, String) async throws -> Void
    let cancel: () -> Void
    let reported: () -> Void

    public init(
        target: ReportTarget, excerpt: String = "", send: @escaping (String, String) async throws -> Void, cancel: @escaping () -> Void,
        reported: @escaping () -> Void,
    ) {
        self.target = target
        self.excerpt = excerpt
        self.send = send
        self.cancel = cancel
        self.reported = reported
    }

    private var title: Text {
        switch target {
        case let .person(person): Text("Report \(person.personName)", bundle: .module)
        case .projectMessage: Text("Report message", bundle: .module)
        case .dosiReply: Text("Report Dosi reply", bundle: .module)
        case .agentReply: Text("Report reply", bundle: .module)
        case .image: Text("Report image", bundle: .module)
        case .sketch: Text("Report sketch", bundle: .module)
        }
    }

    private var disclosure: Text {
        switch target {
        case .person: Text("The server receives your account ID, their username and what you write here.", bundle: .module)
        case .projectMessage: Text("The server receives your account ID, the project and message IDs and what you write here.", bundle: .module)
        default: Text("The server receives your account ID, the type of content and what you write here.", bundle: .module)
        }
    }

    private var optional: Bool {
        switch target {
        case .person, .projectMessage: true
        default: false
        }
    }

    public var body: some View {
        VStack(spacing: 18) {
            if case let .person(person) = target {
                PersonAvatar(name: person.personName, key: person.userId, size: 52)
                    .accessibilityHidden(true)
            }
            VStack(spacing: 6) {
                title.appTextStyle(.title).foregroundStyle(theme.colors.ink)
                Text(verbatim: "\(account.selfName) → \(account.state.reportServer ?? "")")
                    .appTextStyle(.subhead).foregroundStyle(theme.colors.ink)
                disclosure.appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
            }
            .multilineTextAlignment(.center)
            .fixedSize(horizontal: false, vertical: true)
            if !excerpt.isEmpty, note.isEmpty {
                Button {
                    note = ProductInput.clip(excerpt, bytes: ProductInput.reportNoteBytes)
                    writing = true
                } label: { Text("Add excerpt", bundle: .module) }
                    .buttonStyle(.kodosi(.secondary, size: .small))
                    .disabled(sending.running)
            }
            TextField(optional ? String(localized: "What happened (optional)", bundle: .module) : String(localized: "What happened?", bundle: .module),
                      text: $note, axis: .vertical)
                .textFieldStyle(.plain)
                .appTextStyle(.body)
                .foregroundStyle(theme.colors.ink)
                .tint(theme.colors.accent)
                .lineLimit(4 ... 8)
                .focused($writing)
                .padding(12)
                .well(Radius.lg)
                .overlay {
                    RoundedRectangle(cornerRadius: Radius.lg, style: .continuous)
                        .strokeBorder(theme.colors.accent.opacity(writing ? 0.55 : 0), lineWidth: 1.5)
                }
                .disabled(sending.running)
                .onChange(of: note) { _, text in
                    reportId = UUIDv7.generate()
                    let fitting = ProductInput.clip(text, bytes: ProductInput.reportNoteBytes)
                    if fitting != text {
                        note = fitting
                    }
                }
                .accessibilityIdentifier("people.report.note")
            if let failure = sending.failure {
                ErrorNote(message: failure).transition(AnyTransition.rise)
            }
            HStack(spacing: 8) {
                Button(action: cancel) { Text("Cancel", bundle: .module) }
                    .keyboardShortcut(.cancelAction)
                    .buttonStyle(.kodosi(.ghost, size: .large))
                    .accessibilityIdentifier("people.report.cancel")
                Button(action: report) {
                    Text("Send report", bundle: .module).frame(maxWidth: .infinity).shimmer(sending.running)
                }
                .buttonStyle(.kodosi(.primary, size: .large))
                .disabled(!account.isReady || sending.running || (!optional && note.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty))
                .accessibilityIdentifier("people.report.send")
            }
        }
        .animation(theme.motion.spring, value: sending.failure)
        .animation(theme.motion.hover, value: writing)
        .interactiveDismissDisabled(sending.running)
        .onDisappear { sending.cancel() }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("people.report")
    }

    private func report() {
        sending.run {
            try await send(reportId, note)
            // A late answer must not close the next report.
            try Task.checkCancellation()
            reported()
        }
    }
}
