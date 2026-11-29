import KodosiBridge
import KodosiDesign
import SwiftUI

struct ProjectTerminals: View {
    @Environment(AppModel.self) private var model
    @Environment(\.theme) private var theme
    @Environment(\.openRoute) private var openRoute
    let projectId: String
    @State private var moving: String?
    @State private var added = 0
    @State private var newTerminal: NewTerminalRequest?

    var body: some View {
        let sessions = model.terminals.sessions.filter { $0.projectId == projectId }
        let mine = model.terminals.sessions.filter { $0.isOwner && $0.projectId != projectId && $0.status != .closing }
        let friendOnly = model.projects.friendOnly(in: projectId)
        VStack(spacing: 0) {
            if !friendOnly.isEmpty {
                VStack(spacing: 6) {
                    ForEach(friendOnly) { member in
                        FriendOnlyNote(name: member.personName, asked: model.people.outgoing.contains { $0.userId == member.userId }) {
                            befriend(member)
                        }
                    }
                }
                .padding(.horizontal, 16).padding(.top, 12)
                .frame(maxWidth: 760)
            }
            if sessions.isEmpty {
                EmptyState(
                    title: "No terminals here yet",
                    message: "Share one of your terminals with this project. Your friends in the project get full control.",
                ) {
                    TerminalGhost()
                } actions: {
                    ViewThatFits(in: .horizontal) {
                        HStack(spacing: 8) { emptyKeys(mine, stacked: false) }
                        VStack(spacing: 8) { emptyKeys(mine, stacked: true) }
                    }
                }
            } else {
                ScrollView {
                    VStack(alignment: .leading, spacing: 10) {
                        ForEach(sessions) { session in
                            card(session)
                        }
                        ViewThatFits(in: .horizontal) {
                            HStack(spacing: 10) { slots(mine) }
                            VStack(spacing: 10) { slots(mine) }
                        }
                        Text("In a project, each terminal goes to the friends of its owner. They can type, resize and close it.")
                            .appTextStyle(.caption).fontWeight(.regular)
                            .foregroundStyle(theme.colors.inkFaint)
                            .padding(.leading, 4)
                    }
                    .padding(.horizontal, 16)
                    .padding(.vertical, 12)
                    .frame(maxWidth: 760)
                    .frame(maxWidth: .infinity)
                }
            }
        }
        .animation(theme.motion.spring, value: sessions.map(\.id))
        .sensoryFeedback(.success, trigger: added)
        .newTerminalSheet($newTerminal)
    }

    @ContentBuilder
    private func emptyKeys(_ mine: [RuntimeSession], stacked: Bool) -> some View {
        if stacked {
            addKey(mine)
        }
        Button { newTerminal = NewTerminalRequest(projectId: projectId) } label: {
            Label("New terminal", systemImage: "apple.terminal")
        }
        .buttonStyle(.kodosi(mine.isEmpty ? .primary : .secondary))
        .accessibilityIdentifier("projects.terminals.new")
        if !stacked {
            addKey(mine)
        }
    }

    @ContentBuilder
    private func addKey(_ mine: [RuntimeSession]) -> some View {
        if !mine.isEmpty {
            addMenu(mine) {
                Label("Add one of my terminals", systemImage: "plus")
            }
            .buttonStyle(.kodosi(.primary))
        }
    }

    @ContentBuilder
    private func slots(_ mine: [RuntimeSession]) -> some View {
        Button { newTerminal = NewTerminalRequest(projectId: projectId) } label: {
            slot("New terminal", symbol: "apple.terminal")
        }
        .buttonStyle(PressScaleStyle(scale: 0.98))
        .accessibilityIdentifier("projects.terminals.new")
        if !mine.isEmpty {
            addMenu(mine) {
                slot("Add one of my terminals", symbol: "plus")
            }
            .buttonStyle(PressScaleStyle(scale: 0.98))
        }
    }

    private func slot(_ title: LocalizedStringKey, symbol: String) -> some View {
        DashedSlot(radius: Radius.lg) {
            HStack(spacing: 10) {
                Image(systemName: symbol).font(.system(size: 14, weight: .semibold))
                Text(title).appTextStyle(.subhead)
            }
            .foregroundStyle(theme.colors.inkMuted)
            .multilineTextAlignment(.center)
            .padding(.vertical, 10)
            .padding(.horizontal, 12)
            .frame(maxWidth: .infinity, minHeight: 56)
        }
    }

    private func card(_ session: RuntimeSession) -> some View {
        TerminalListCard(session: session, sign: model.terminals.sign(of: session), viewers: model.viewers(of: session), badged: false) {
            openRoute(TerminalRoute(sessionId: session.id))
        }
        .disabled(!session.canOpen || moving == session.id)
        .contextMenu {
            if session.isOwner {
                Button(role: .destructive) { move(session, to: nil) } label: {
                    Label("Remove from project", systemImage: "minus.circle")
                }
            }
        }
        .accessibilityIdentifier("projects.terminal.\(AccessibilityIdentifier.token(session.id))")
    }

    private func addMenu(_ mine: [RuntimeSession], @ContentBuilder label: () -> some View) -> some View {
        Menu {
            ForEach(mine) { session in
                Button { move(session, to: projectId) } label: {
                    Text(session.name)
                    Text(session.projectName.map { String(localized: "In \($0)") } ?? session.hostLabel)
                }
            }
        } label: {
            label()
        }
        .menuStyle(.button)
        .disabled(moving != nil)
        .accessibilityIdentifier("projects.terminals.add")
    }

    private func befriend(_ member: ProjectMemberEntry) {
        let people = model.people
        if let request = people.incoming.first(where: { $0.userId == member.userId }) {
            people.accept(request)
            return
        }
        let notices = model.notices
        Task {
            do {
                try await people.add(member.handle)
            } catch RuntimeError.refused {
            } catch {
                notices.show(error)
            }
        }
    }

    private func move(_ session: RuntimeSession, to project: String?) {
        guard moving == nil else { return }
        let terminals = model.terminals
        let projects = model.projects
        guard let current = terminals.session(session.id), current.incarnationId == session.incarnationId else {
            model.notices.show(String(localized: "This terminal changed. Try again."))
            return
        }
        moving = session.id
        Task {
            defer { moving = nil }
            do {
                try await terminals.mutate("session.attachProject", session: current, fields: ["projectId": project.map(JSONValue.string) ?? .null])
                if project != nil {
                    added += 1
                }
            } catch {
                projects.report(error)
            }
        }
    }
}
