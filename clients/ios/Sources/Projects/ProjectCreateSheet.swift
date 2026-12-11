import KodosiBridge
import KodosiDesign
import SwiftUI

struct ProjectCreateSheet: View {
    @Environment(AppModel.self) private var model
    @Environment(\.theme) private var theme
    @Environment(\.dismiss) private var dismiss
    let created: (String) -> Void
    @State private var name = ""
    @State private var invited: Set<String> = []
    @State private var creating = false
    @State private var failure: String?
    @State private var made = 0
    @FocusState private var focused: Bool

    private var valid: Bool {
        ProductInput.validName(name)
    }

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(spacing: 22) {
                    VStack(spacing: 18) {
                        ProjectSigil(key: name.isEmpty ? "new" : name, size: 68)
                            .animation(theme.motion.spring, value: name)
                        TextField("Launch week", text: $name)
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
                    friends
                    if let failure {
                        ErrorNote(message: failure).transition(AnyTransition.rise)
                    }
                }
                .padding(20)
                .frame(maxWidth: 520)
                .frame(maxWidth: .infinity)
                .animation(theme.motion.spring, value: failure)
                .animation(theme.motion.snappy, value: invited)
            }
            .background(theme.colors.surface)
            .navigationTitle("New project")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }
                        .buttonStyle(.kodosi(.ghost, size: .small))
                        .fixedSize()
                        .accessibilityIdentifier("projects.create.cancel")
                }
                .sharedBackgroundVisibility(.hidden)
                ToolbarItem(placement: .confirmationAction) {
                    Button(action: create) {
                        Text(creating ? "Making…" : "Make project").shimmer(creating)
                    }
                    .buttonStyle(.kodosi(.primary, size: .small))
                    .fixedSize()
                    .disabled(!valid || creating)
                    .accessibilityIdentifier("projects.create.confirm")
                }
                .sharedBackgroundVisibility(.hidden)
            }
        }
        .presentationDetents([.medium, .large])
        .kodosiSheet()
        .interactiveDismissDisabled(creating)
        .sensoryFeedback(.success, trigger: made)
        .sensoryFeedback(.selection, trigger: invited)
        .onAppear { focused = true }
    }

    private var friends: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("Invite friends").appTextStyle(.subhead).foregroundStyle(theme.colors.inkMuted).padding(.leading, 4)
            if model.people.friends.isEmpty {
                Text("Add friends in Settings to invite them.")
                    .appTextStyle(.footnote)
                    .foregroundStyle(theme.colors.inkMuted)
                    .padding(.leading, 4)
            } else {
                VStack(alignment: .leading, spacing: 14) {
                    FlowLayout(spacing: 10) {
                        ForEach(model.people.friends) { friend in
                            choice(friend)
                        }
                    }
                    ForEach(model.people.friends.filter(\.identityChanged)) { friend in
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
        .disabled(friend.identityChanged || creating)
        .accessibilityLabel(Text(friend.personName))
        .accessibilityValue(friend.identityChanged ? Text("New identity") : Text(verbatim: ""))
        .accessibilityHint(friend.identityChanged ? Text("Their identity changed. Trust them in Friends first.") : Text(verbatim: ""))
        .accessibilityAddTraits(selected ? .isSelected : [])
        .accessibilityIdentifier("projects.create.friend.\(AccessibilityIdentifier.token(friend.userId))")
    }

    private func create() {
        guard valid, !creating else { return }
        creating = true
        failure = nil
        let friends = model.people.friends.map(\.userId).filter { invited.contains($0) }
        Task {
            defer { creating = false }
            do {
                let projectId = try await model.projects.create(name: name, inviting: friends)
                made += 1
                created(projectId)
                dismiss()
            } catch is CancellationError {
                return
            } catch {
                failure = error.localizedDescription
            }
        }
    }
}
