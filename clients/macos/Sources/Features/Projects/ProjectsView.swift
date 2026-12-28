import KodosiApp
import KodosiBridge
import KodosiDesign
import SwiftUI

struct ProjectsView: View {
    @Environment(AppDependencies.self) private var deps

    var body: some View {
        if let projectId = deps.workbench.selectedProjectId {
            Group {
                if let project = deps.projects.project(projectId) {
                    ProjectView(project: project, state: deps.projects.view(projectId), workspace: deps.workbench.workspace(of: projectId))
                        .id(projectId)
                        .transition(.opacity)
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
    @State private var making = Attempt()
    @State private var pending: (id: String, launcher: LauncherState)?
    @State private var location: NewSession?
    @State private var menu: LauncherMenu?
    @FocusState private var focused: Bool

    /// Something is typed. Whether it can be a name, the engine says.
    private var valid: Bool {
        !name.allSatisfy(\.isWhitespace) && (location?.chosenFolder == nil || location?.available == true)
    }

    var body: some View {
        VStack(spacing: 22) {
            ProjectSigil(key: name.isEmpty ? "new" : name, size: 64)
                .animation(theme.motion.spring, value: name)
            VStack(spacing: 6) {
                Text("Name your project").appTextStyle(.title).foregroundStyle(theme.colors.ink)
                Text("Invite friends after. Your sessions in the project go to your friends.")
                    .appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted).multilineTextAlignment(.center)
            }
            TextField("Launch week", text: $name)
                .disabled(making.running || pending != nil)
                .textFieldStyle(WellTextFieldStyle(radius: Radius.lg)).startsFocused($focused)
                .onSubmit(create).accessibilityIdentifier("projects.create.name")
            if let location {
                ViewThatFits(in: .horizontal) {
                    HStack { folderKeys(location) }
                    VStack { folderKeys(location) }
                }
                .disabled(making.running)
            }
            if let error = making.failure {
                ErrorNote(message: error)
            }
            HStack(spacing: 8) {
                Button("Cancel") { deps.workbench.close(.newProject) }.keyboardShortcut(.cancelAction).buttonStyle(.kodosi(.ghost, size: .large))
                Button(action: create) {
                    Text(making.running ? "Making…" : pending == nil ? "Make project" : "Try again").frame(maxWidth: .infinity).shimmer(making.running)
                }
                .buttonStyle(.kodosi(.primary, size: .large)).disabled(making.running || !valid)
                .accessibilityIdentifier("projects.create.confirm")
            }
        }
        .padding(28).frame(width: 400)
        .onAppear { location = NewSession(deps) }
    }

    @ContentBuilder private func folderKeys(_ location: NewSession) -> some View {
        LauncherComputerKey(new: location, menu: $menu, remember: false)
        HStack(spacing: 5) {
            LauncherFolderKey(new: location, menu: $menu, placeholder: String(localized: "Default folder"))
                .disabled(!location.available)
            if location.chosenFolder != nil {
                IconButton(title: "Clear", symbol: .close, identifier: "projects.create.clearFolder", size: 26) {
                    location.choose(folder: nil, on: location.launcher)
                }
            }
        }
    }

    private func create() {
        guard valid else { return }
        making.run {
            let folder = location.flatMap { draft in draft.chosenFolder.map { (draft.launcher, $0) } }
            let id = try await deps.projects.create(name: name, inviting: [], folder: folder, resuming: pending) { pending = ($0, $1) }
            deps.workbench.close(.newProject)
            deps.openProject(id: id)
        }
    }
}
