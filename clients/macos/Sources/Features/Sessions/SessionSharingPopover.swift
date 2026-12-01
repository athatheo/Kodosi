import KodosiBridge
import KodosiDesign
import SwiftUI

struct SessionSharingPopover: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    @Environment(\.closePanel) private var dismiss
    let session: RuntimeSession
    @State private var people: Set<String> = []
    @State private var originalPeople: Set<String> = []
    @State private var projectId: String?
    @State private var saving = false
    @State private var error: String?

    private var current: RuntimeSession {
        deps.session(session.id) ?? session
    }

    private var changed: Bool {
        projectId != current.projectId || people != originalPeople
    }

    /// People are shared by the computer that runs the terminal, so they wait for it.
    private var offline: Bool {
        current.kind == .remote && current.status == .offline
    }

    private var actionTitle: String {
        if projectId != current.projectId {
            if let projectId, let name = deps.projects.entries.first(where: { $0.id == projectId })?.name {
                return String(localized: "Share with project \(name)")
            }
            return String(localized: "Stop sharing")
        }
        if !changed, projectId != nil || !people.isEmpty {
            return String(localized: "Shared")
        }
        if people.isEmpty {
            return originalPeople.isEmpty ? String(localized: "Share") : String(localized: "Stop sharing")
        }
        if people.count == 1, let id = people.first {
            return String(localized: "Share with \(deps.personName(id))")
        }
        return String(localized: "Share with \(people.count) people")
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 18) {
            HStack(spacing: 11) {
                AgentMark(session: session, size: 34)
                VStack(alignment: .leading, spacing: 2) {
                    Text("Share \(session.name)").appTextStyle(.headline).foregroundStyle(theme.colors.ink).lineLimit(1)
                    Label("Encrypted end to end", icon: .lock.fill).appTextStyle(.caption).foregroundStyle(theme.colors.inkMuted)
                }
                Spacer()
                IconButton(title: "Close", symbol: .close, identifier: "sharing.close") { dismiss() }
            }
            let here = deps.viewers(of: current)
            if !here.isEmpty {
                HStack(spacing: 8) {
                    AvatarStack(people: here, size: 22, ring: theme.colors.raised)
                    Text("Here now").appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
                }
            }
            if !deps.account.isReady {
                Button(deps.signInPrompt ?? String(localized: "Sign in")) {
                    dismiss()
                    deps.beginSignIn()
                }.buttonStyle(.kodosi(.primary)).frame(maxWidth: .infinity).disabled(deps.account.signingIn)
            } else {
                choices
                if let error {
                    ErrorNote(message: error).transition(AnyTransition.rise)
                }
                Button(action: save) {
                    Text(saving ? String(localized: "Sharing…") : actionTitle).frame(maxWidth: .infinity).shimmer(saving)
                }
                .buttonStyle(.kodosi(.primary, size: .large)).disabled(saving || !changed)
                .accessibilityIdentifier("sharing.save")
                Text("Everyone you share with gets full control of this session.")
                    .appTextStyle(.caption).fontWeight(.regular).foregroundStyle(theme.colors.inkFaint)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .padding(20)
        .popoverSheet(width: 360)
        .animation(theme.motion.snappy, value: people)
        .animation(theme.motion.snappy, value: projectId)
        .animation(theme.motion.spring, value: error)
        .onAppear {
            originalPeople = Set(current.sharedWith); people = originalPeople; projectId = current.projectId
        }
        .onChange(of: deps.accountEpoch) { _, _ in dismiss() }
    }

    @ContentBuilder
    private var choices: some View {
        if !deps.projects.entries.isEmpty {
            VStack(alignment: .leading, spacing: 8) {
                Text("A project").appTextStyle(.caption).foregroundStyle(theme.colors.inkFaint)
                FlowLayout(spacing: 6) {
                    ForEach(deps.projects.entries) { project in
                        let selected = projectId == project.id
                        Button {
                            projectId = selected ? nil : project.id
                            if !selected {
                                people = originalPeople
                            }
                        } label: {
                            ProjectChoice(name: project.name, key: project.id, selected: selected)
                        }
                        .buttonStyle(PressScaleStyle()).disabled(saving)
                        .accessibilityAddTraits(selected ? .isSelected : [])
                    }
                }
            }
        }
        if projectId == nil, current.projectId == nil {
            VStack(alignment: .leading, spacing: 8) {
                Text("Friends").appTextStyle(.caption).foregroundStyle(theme.colors.inkFaint)
                if offline {
                    Text("\(current.hostLabel) is offline. Share with friends when it is back.")
                        .appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
                        .fixedSize(horizontal: false, vertical: true)
                }
                if deps.people.friends.isEmpty {
                    Button { dismiss(); deps.workbench.section = .people } label: { Label("Add a friend", icon: .personAdd) }
                        .buttonStyle(.kodosi(.secondary))
                } else {
                    ScrollView {
                        FlowLayout(spacing: 10) {
                            ForEach(deps.people.friends) { friend in friendChip(friend) }
                        }
                        .padding(3)
                    }
                    .frame(maxHeight: 170)
                }
            }
            .transition(.opacity)
        }
    }

    private func friendChip(_ friend: FriendEntry) -> some View {
        let name = friend.personName
        let selected = people.contains(friend.userId)
        let blocked = friend.identityChanged && !selected
        return Button {
            if selected {
                people.remove(friend.userId)
            } else {
                people.insert(friend.userId)
            }
        } label: {
            FriendChoice(name: name, key: friend.userId, selected: selected, changed: friend.identityChanged, blocked: blocked)
        }
        .buttonStyle(PressScaleStyle()).disabled(saving || blocked || offline)
        .help(blocked ? String(localized: "Their identity changed. Trust them in Friends first.") : "\(name) (@\(friend.handle))")
        .accessibilityLabel(Text(verbatim: "\(name) (@\(friend.handle))"))
        .accessibilityValue(friend.identityChanged ? Text("New identity") : Text(verbatim: ""))
        .accessibilityAddTraits(selected ? .isSelected : [])
    }

    private func save() {
        saving = true
        error = nil
        Task {
            defer { saving = false }
            do {
                if projectId != current.projectId {
                    try await deps.mutateSession("session.attachProject", session: session,
                                                 fields: ["projectId": projectId.map(JSONValue.string) ?? .null])
                } else {
                    try await deps.mutateSession("session.share", session: session, fields: [
                        "userIds": .array(people.sorted().map(JSONValue.string)),
                        "expectedUserIds": .array(originalPeople.sorted().map(JSONValue.string)),
                    ])
                }
                dismiss()
            } catch RuntimeError.refused {
            } catch {
                self.error = error.localizedDescription
            }
        }
    }
}
