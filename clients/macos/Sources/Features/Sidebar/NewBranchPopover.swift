import KodosiBridge
import KodosiDesign
import SwiftUI

struct NewBranchPopover: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    @Environment(\.closePanel) private var dismiss
    let directory: String
    @State private var branch = ""
    @State private var starting = Attempt()
    @FocusState private var focused: Bool

    private var name: String {
        branch.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    private var ready: Bool {
        !starting.running && !name.isEmpty
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Label("New branch", icon: .branch).appTextStyle(.headline).foregroundStyle(theme.colors.ink)
            TextField("Branch name", text: $branch)
                .textFieldStyle(WellTextFieldStyle()).focused($focused)
                .onSubmit(start).accessibilityIdentifier("branch.name")
            Text("The session starts in a separate folder for this branch.")
                .appTextStyle(.caption).fontWeight(.regular).foregroundStyle(theme.colors.inkFaint)
                .fixedSize(horizontal: false, vertical: true)
            if let error = starting.failure {
                ErrorNote(message: error)
            }
            Button(action: start) {
                Text(starting.running ? "Starting…" : "Start").frame(maxWidth: .infinity).shimmer(starting.running)
            }
            .buttonStyle(.kodosi(.primary)).disabled(!ready)
            .accessibilityIdentifier("branch.start")
        }
        .padding(16)
        .popoverSheet(width: 280)
        .task {
            if let suggested = await deps.sessions.suggestedBranch(), branch.isEmpty {
                branch = suggested
            }
            focused = true
        }
    }

    private func start() {
        guard ready else { return }
        starting.run {
            try await deps.open(SessionStart(name: name, directory: directory, branch: name))
            dismiss()
        }
    }
}
