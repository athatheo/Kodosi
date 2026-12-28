import KodosiBridge
import KodosiDesign
import SwiftUI

struct ProjectCreateSheet: View {
    @Environment(AppModel.self) private var model
    @Environment(PeopleStore.self) private var people
    @Environment(ProjectStore.self) private var projects
    @Environment(\.theme) private var theme
    @Environment(\.dismiss) private var dismiss
    let created: (String) -> Void
    @State private var name = ""
    @State private var invited: Set<String> = []
    @State private var making = Attempt()
    @State private var pending: (id: String, launcher: LauncherState)?
    @State private var folder: (launcher: LauncherState, path: String)?
    @State private var browsing = false
    @FocusState private var focused: Bool

    /// Something is typed. Whether it can be a name, the engine says.
    private var valid: Bool {
        !name.allSatisfy(\.isWhitespace) && (folder == nil || model.power[folder?.launcher.computer]?.canStart == true)
    }

    var body: some View {
        VStack(spacing: 22) {
            VStack(spacing: 18) {
                ProjectSigil(key: name.isEmpty ? "new" : name, size: 68)
                    .animation(theme.motion.spring, value: name)
                TextField("Launch week", text: $name)
                    .disabled(making.running || pending != nil)
                    .focused($focused)
                    .submitLabel(.done)
                    .onSubmit(create)
                    .accessibilityLabel(Text("Project name"))
                    .accessibilityIdentifier("projects.create.name")
                Text("Everyone in the project shares its conversation. Your sessions in it go to your friends.")
                    .appTextStyle(.caption).fontWeight(.regular)
                    .foregroundStyle(theme.colors.inkFaint)
                    .multilineTextAlignment(.center)
            }
            if let computer = folder?.launcher.computer ?? model.preferredPlace?.computer {
                folderRow(computer)
            }
            friends
            if let failure = making.failure {
                ErrorNote(message: failure).transition(AnyTransition.rise)
            }
        }
        .animation(theme.motion.spring, value: making.failure)
        .animation(theme.motion.snappy, value: invited)
        .sheetPage(Text("New project"), width: 520, detents: [.medium, .large], leave: .cancel("projects.create.cancel", busy: making.running)) {
            Button(action: create) {
                Text(making.running ? "Making…" : pending == nil ? "Make project" : "Try again").shimmer(making.running)
            }
            .disabled(!valid || making.running)
            .accessibilityIdentifier("projects.create.confirm")
        }
        .sensoryFeedback(.success, trigger: making.done)
        .sensoryFeedback(.selection, trigger: invited)
        .onAppear { focused = true }
    }

    private func folderRow(_ computer: String) -> some View {
        HStack {
            Button { browsing = true } label: {
                SheetRow(title: String(localized: "Default folder"), subtitle: folder.map { $0.launcher.places?.shown($0.path) ?? $0.path },
                         monoSubtitle: true)
                {
                    IconTile(symbol: .folder, tint: TileTint.teal, size: 28)
                } trailing: { Disclosure() }
            }
            .buttonStyle(ListRowButtonStyle())
            .accessibilityIdentifier("projects.create.folder")
            if folder != nil {
                IconButton(title: "Clear", symbol: .close, identifier: "projects.create.clearFolder", size: 44) { folder = nil }
            }
        }
        .raised(Radius.xl)
        .disabled(making.running)
        .sheet(isPresented: $browsing) {
            ProjectFolderSheet(computer: computer, current: folder) { path, launcher in
                folder = (launcher, path)
                browsing = false
            }
        }
    }

    private var friends: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("Invite friends").appTextStyle(.subhead).foregroundStyle(theme.colors.inkMuted).padding(.leading, 4)
            if people.friends.isEmpty {
                Text("Add friends in Settings to invite them.")
                    .appTextStyle(.footnote)
                    .foregroundStyle(theme.colors.inkMuted)
                    .padding(.leading, 4)
            } else {
                VStack(alignment: .leading, spacing: 14) {
                    FlowLayout(spacing: 10) {
                        ForEach(people.friends) { friend in
                            choice(friend)
                        }
                    }
                    ForEach(people.friends.filter(\.identityChanged)) { friend in
                        ChangedIdentityNote(name: friend.personName)
                    }
                }
                .padding(12)
                .frame(maxWidth: .infinity, alignment: .leading)
                .raised(Radius.xl)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private func choice(_ friend: FriendEntry) -> some View {
        let selected = invited.contains(friend.userId)
        return Button {
            if selected {
                invited.remove(friend.userId)
            } else {
                invited.insert(friend.userId)
            }
        } label: {
            FriendChoice(name: friend.personName, key: friend.userId, selected: selected, changed: friend.identityChanged,
                         blocked: friend.identityChanged && !selected)
        }
        .buttonStyle(PressScaleStyle())
        .disabled(friend.identityChanged || making.running)
        .accessibilityLabel(Text(friend.personName))
        .accessibilityValue(friend.identityChanged ? Text("New identity") : Text(verbatim: ""))
        .accessibilityHint(friend.identityChanged ? Text("Their identity changed. Trust them in Friends first.") : Text(verbatim: ""))
        .accessibilityAddTraits(selected ? .isSelected : [])
        .accessibilityIdentifier("projects.create.friend.\(AccessibilityIdentifier.token(friend.userId))")
    }

    private func create() {
        guard valid else { return }
        let friends = people.friends.map(\.userId).filter { invited.contains($0) }
        making.run {
            let id = try await projects.create(name: name, inviting: friends, folder: folder, resuming: pending) { pending = ($0, $1) }
            created(id)
            dismiss()
        }
    }
}

private struct ProjectFolderSheet: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    @State var computer: String
    let current: (launcher: LauncherState, path: String)?
    let pick: (String, LauncherState) -> Void
    @State private var folders: [FolderRoute] = []

    var body: some View {
        NavigationStack(path: $folders) {
            VStack(spacing: 0) {
                LauncherComputerRow(computer: computer) { computer = $0 }
                    .accessibilityIdentifier("projects.create.computer")
                if model.power[computer]?.canStart == true {
                    page(FolderRoute(computer: computer, path: nil))
                } else {
                    Spacer()
                }
            }
            .sheetBar(Text("Default folder"), leave: .cancel("projects.create.folder.cancel")) { dismiss() }
            .navigationDestination(for: FolderRoute.self) { page($0) }
        }
        .kodosiSheet()
    }

    private func page(_ route: FolderRoute) -> some View {
        FolderPage(
            launcher: model.launcher(for: route.computer), computer: model.computerName(route.computer), path: route.path,
            current: current?.launcher.computer == route.computer ? current?.path : nil,
            open: { folders.append(FolderRoute(computer: route.computer, path: $0)) }, pick: pick,
        )
        .id(route.computer)
    }
}
