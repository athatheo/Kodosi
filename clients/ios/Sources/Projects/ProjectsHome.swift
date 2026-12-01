import KodosiBridge
import KodosiDesign
import SwiftUI

struct ProjectsHome: View {
    @Environment(AppModel.self) private var model
    @Environment(\.theme) private var theme
    @Environment(\.openRoute) private var openRoute
    @State private var query = ""
    @State private var showsNewProject = false
    @State private var opened: ProjectRoute?
    @State private var confirming: ProjectEntry?
    @State private var created: String?

    private var projects: ProjectStore {
        model.projects
    }

    private var shown: [ProjectEntry] {
        let needle = query.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !needle.isEmpty else { return projects.entries }
        return projects.entries.filter { $0.name.localizedStandardContains(needle) }
    }

    var body: some View {
        let shown = shown
        let placeholder = Placeholder(listed: projects.listed, empty: query.isEmpty && projects.entries.isEmpty && projects.invitations.isEmpty)
        List {
            invitationsSection
            projectsSection(shown)
            placeholderRow(placeholder)
        }
        .listStyle(.plain)
        .scrollContentBackground(.hidden)
        .background(theme.colors.surface)
        .readableWidth()
        .overlay {
            if !query.isEmpty, shown.isEmpty {
                NothingMatches()
            }
        }
        .tabPage("Projects", facts: facts)
        .toolbar {
            ToolbarItem(placement: .primaryAction) {
                IconButton(title: "New project", symbol: .add, identifier: "projects.new", size: 32) { showsNewProject = true }
            }
            .sharedBackgroundVisibility(.hidden)
        }
        .pageSearch($query, prompt: Text("Find a project"))
        .refreshable { await projects.refreshList() }
        .task(id: projects.entries.map(\.id)) { await projects.prefetchDetails() }
        .animation(theme.motion.fade, value: placeholder)
        .animation(theme.motion.spring, value: projects.entries.map(\.id))
        .animation(theme.motion.spring, value: projects.invitations.map(\.id))
        .sheet(isPresented: $showsNewProject, onDismiss: openCreated) {
            ProjectCreateSheet { created = $0 }
        }
        .confirmationDialog(confirmationTitle, item: $confirming, titleVisibility: .visible) { project in
            if projects.isOwner(of: project.id) {
                Button("Delete project", role: .destructive) { projects.run { try await projects.delete(project.id) } }
                    .accessibilityIdentifier("projects.delete.confirm")
            } else {
                Button("Leave project", role: .destructive) { projects.run { try await projects.leave(project.id) } }
                    .accessibilityIdentifier("projects.leave.confirm")
            }
        } message: { project in
            if projects.isOwner(of: project.id) {
                Text("Its conversation and sharing end. Sessions keep running.")
            } else {
                Text("You lose its sessions and conversation until someone invites you again.")
            }
        }
        .navigationDestination(for: ProjectRoute.self) { ProjectScreen(projectId: $0.projectId) }
        .navigationDestination(for: SessionRoute.self) { SessionScreen(sessionId: $0.sessionId) }
        .navigationDestination(item: $opened) { ProjectScreen(projectId: $0.projectId) }
    }

    @ContentBuilder
    private var invitationsSection: some View {
        if query.isEmpty, !projects.invitations.isEmpty {
            ForEach(projects.invitations) { invitation in
                ProjectInvitationRow(invitation: invitation) { opened = ProjectRoute(projectId: $0) }
                    .cardRow(top: 6, bottom: 6)
            }
        }
    }

    @ContentBuilder
    private func projectsSection(_ shown: [ProjectEntry]) -> some View {
        ForEach(shown) { project in
            projectCard(project)
        }
        if query.isEmpty, projects.listed, !projects.entries.isEmpty {
            Button { showsNewProject = true } label: {
                DashedSlot(radius: Radius.xl) {
                    HStack(spacing: 10) {
                        Image(icon: .add).font(.system(size: 16, weight: .semibold))
                        Text("New project").appTextStyle(.subhead)
                    }
                    .foregroundStyle(theme.colors.inkMuted)
                    .padding(.vertical, 10)
                    .frame(maxWidth: .infinity, minHeight: 64)
                }
            }
            .buttonStyle(PressScaleStyle(scale: 0.98))
            .accessibilityIdentifier("projects.slot.new")
            .cardRow(top: 6, bottom: 6)
        }
        if projects.listTruncated {
            Text("Some projects are not shown.")
                .appTextStyle(.caption).fontWeight(.regular)
                .foregroundStyle(theme.colors.inkFaint)
                .cardRow()
        }
    }

    private func projectCard(_ project: ProjectEntry) -> some View {
        let owner = projects.isOwner(of: project.id)
        return ProjectListCard(project: project) { openRoute(ProjectRoute(projectId: project.id)) }
            .cardRow(top: 6, bottom: 6)
            .swipeActions(edge: .trailing, allowsFullSwipe: false) {
                Button(role: .destructive) { confirming = project } label: {
                    if owner {
                        Label("Delete", icon: .trash)
                    } else {
                        Label("Leave", icon: .leave)
                    }
                }
                .tint(theme.colors.danger)
            }
            .contextMenu {
                if project.unread {
                    Button { projects.markUnread(project.id, false) } label: { Label("Mark as read", icon: .answered) }
                } else {
                    Button { projects.markUnread(project.id, true) } label: { Label("Mark as unread", icon: .appBadge) }
                }
                Button(role: .destructive) { confirming = project } label: {
                    if owner {
                        Label("Delete project…", icon: .trash)
                    } else {
                        Label("Leave project…", icon: .leave)
                    }
                }
            }
            .accessibilityIdentifier("projects.row.\(AccessibilityIdentifier.token(project.id))")
    }

    private enum Placeholder: Equatable {
        case loading, noProjects

        init?(listed: Bool, empty: Bool) {
            if !listed {
                self = .loading
            } else if empty {
                self = .noProjects
            } else {
                return nil
            }
        }
    }

    @ContentBuilder
    private func placeholderRow(_ placeholder: Placeholder?) -> some View {
        switch placeholder {
        case .loading:
            ProjectListSkeleton()
                .cardRow()
        case .noProjects:
            EmptyState(
                title: "Make your first project",
                message: "A project gathers sessions from any folder and computer, with its tasks and repositories. Invite friends when you want.",
            ) {
                ProjectSigil(key: "kodosi", size: 64)
            } actions: {
                Button { showsNewProject = true } label: { Label("New project", icon: .add) }
                    .buttonStyle(.kodosi(.primary))
                    .accessibilityIdentifier("projects.empty.new")
            }
            .frame(minHeight: 420)
            .cardRow()
        case nil:
            EmptyView()
        }
    }

    private var facts: String {
        guard !projects.entries.isEmpty else { return "" }
        let shared = model.terminals.sessions.count { $0.projectId != nil && $0.status != .closing }
        return "\(Counted.projects(projects.entries.count)) · " + String(localized: "\(shared) shared sessions")
    }

    private func openCreated() {
        guard let created else { return }
        self.created = nil
        opened = ProjectRoute(projectId: created)
    }

    private var confirmationTitle: String {
        guard let confirming else { return "" }
        return projects.isOwner(of: confirming.id)
            ? String(localized: "Delete \(confirming.name)?")
            : String(localized: "Leave \(confirming.name)?")
    }
}

private struct ProjectListSkeleton: View {
    var body: some View {
        VStack(spacing: 12) {
            ForEach(0 ..< 3, id: \.self) { index in
                VStack(alignment: .leading, spacing: 10) {
                    SkeletonBlock(width: 44, height: 44, radius: 13)
                    SkeletonBlock(width: 120, height: 12)
                    SkeletonBlock(width: index.isMultiple(of: 2) ? 150 : 210, height: 10)
                }
                .padding(16)
                .frame(maxWidth: .infinity, alignment: .leading)
                .raised(Radius.xl)
            }
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Text("Loading"))
    }
}
