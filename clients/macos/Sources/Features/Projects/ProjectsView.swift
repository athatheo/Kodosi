import KodosiBridge
import KodosiDesign
import SwiftUI

struct ProjectsView: View {
    @Environment(AppDependencies.self) private var deps

    var body: some View {
        if let projectId = deps.workbench.selectedProjectId {
            Group {
                if let detail = deps.projects.details[projectId] {
                    ProjectView(detail: detail, state: deps.projects.view(projectId), workspace: deps.projectWorkspace(projectId))
                        .id(projectId)
                        .transition(.opacity)
                } else if let failure = deps.projects.detailFailures[projectId] {
                    ProjectRecovery(message: failure) { Task { await deps.projects.open(projectId) } }
                } else {
                    ProjectSkeleton()
                }
            }
            .showsProject(projectId, in: deps.projects)
        }
    }
}

struct NewProjectSheet: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    @State private var name = ""
    @State private var creating = false
    @State private var error: String?
    @FocusState private var focused: Bool

    private var valid: Bool {
        ProductInput.validName(name)
    }

    var body: some View {
        VStack(spacing: 22) {
            ProjectSigil(key: name.isEmpty ? "new" : name, size: 64)
                .animation(theme.motion.spring, value: name)
            VStack(spacing: 6) {
                Text("Name your project").appTextStyle(.title).foregroundStyle(theme.colors.ink)
                Text("Invite friends after. Your terminals in the project go to your friends.")
                    .appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted).multilineTextAlignment(.center)
            }
            TextField("Launch week", text: $name)
                .textFieldStyle(WellTextFieldStyle(radius: Radius.lg)).focused($focused)
                .onSubmit(create).accessibilityIdentifier("projects.create.name")
            if let error {
                ErrorNote(message: error)
            }
            HStack(spacing: 8) {
                Button("Cancel") { deps.workbench.showsNewProject = false }.keyboardShortcut(.cancelAction).buttonStyle(.kodosi(.ghost, size: .large))
                Button(action: create) {
                    Text(creating ? "Making…" : "Make project").frame(maxWidth: .infinity).shimmer(creating)
                }
                .buttonStyle(.kodosi(.primary, size: .large)).disabled(creating || !valid)
                .accessibilityIdentifier("projects.create.confirm")
            }
        }
        .padding(28).frame(width: 400)
        .onAppear { focused = true }
    }

    private func create() {
        guard valid, !creating else { return }
        creating = true
        error = nil
        Task {
            defer { creating = false }
            do {
                let id = try await deps.projects.create(name: name, inviting: [])
                deps.workbench.showsNewProject = false
                name = ""
                deps.openProject(id: id)
            } catch { self.error = error.localizedDescription }
        }
    }
}
