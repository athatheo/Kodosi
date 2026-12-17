import KodosiBridge
import KodosiDesign
import SwiftUI

struct ProjectScreen: View {
    @Environment(AppModel.self) private var model
    @Environment(\.theme) private var theme
    @Environment(\.horizontalSizeClass) private var sizeClass
    @Environment(\.verticalSizeClass) private var height
    @Environment(\.dismiss) private var dismiss
    @Environment(\.openRoute) private var openRoute
    let projectId: String
    @State private var width: CGFloat = 0
    @State private var leaving = false

    private var projects: ProjectStore {
        model.projects
    }

    private var wide: Bool {
        sizeClass == .regular && width >= 720
    }

    var body: some View {
        @Bindable var screen = model.projectScreen(projectId)
        let kind = contentKind(screen)
        content(kind, screen: screen)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(wide || screen.section != .conversation ? theme.colors.surface : theme.colors.sheet)
            .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { width = $0 }
            .navigationTitle(projects.project(projectId)?.name ?? "")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { toolbar(screen) }
            .toolbarVisibility(wide ? .automatic : .hidden, for: .tabBar)
            .safeAreaBar(edge: .top) {
                if !wide, height != .compact, kind != .departed {
                    sectionPicker(screen)
                        .background(screen.section == .conversation ? theme.colors.sheet : theme.colors.surface)
                }
            }
            .showsProject(projectId, in: projects)
            .sheet(isPresented: $screen.showsInfo, onDismiss: finishLeaving) {
                ProjectInfoSheet(projectId: projectId) {
                    leaving = true
                    screen.showsInfo = false
                }
            }
            .sheet(item: $screen.selectedText) { SelectableTextSheet(text: $0.text) }
            .memberAction($screen.memberAction, people: model.people)
            .environment(\.openURL, OpenURLAction(handler: open))
            .sensoryFeedback(.selection, trigger: screen.section) { _, _ in !wide }
            .sensoryFeedback(.selection, trigger: screen.shownSection) { _, _ in wide }
    }

    private enum ContentKind: Equatable {
        case leaving, departed, failed(String), loading, sections
    }

    private func contentKind(_ screen: ProjectScreenState) -> ContentKind {
        if leaving {
            return .leaving
        }
        if projects.departed.contains(projectId) {
            return .departed
        }
        if projects.project(projectId) == nil {
            return projects.detailFailures[projectId].map(ContentKind.failed) ?? .loading
        }
        let drawsSnapshot = wide || screen.section != .sessions
        let state = projects.view(projectId)
        if drawsSnapshot, projects.snapshots[projectId] == nil {
            if !state.loading, state.readFailure != nil || state.readAttempted {
                return .failed(state.readFailure ?? "")
            }
            return .loading
        }
        return .sections
    }

    private func content(_ kind: ContentKind, screen: ProjectScreenState) -> some View {
        ZStack {
            switch kind {
            case .leaving:
                Color.clear
            case .departed:
                EmptyState(title: "You are no longer in this project", message: "It ended, or someone removed you.") {
                    ProjectSigil(key: projectId, size: 56)
                } actions: {
                    Button("Back to projects") { dismiss() }
                        .buttonStyle(.kodosi(.primary))
                        .accessibilityIdentifier("projects.departed.back")
                }
                .transition(.opacity)
            case let .failed(failure):
                ProjectRecovery(message: failure) { Task { await projects.open(projectId) } }
                    .transition(.opacity)
            case .loading:
                ProjectSkeleton()
                    .transition(.opacity)
            case .sections:
                sections(screen)
                    .transition(.opacity)
            }
        }
        .animation(theme.motion.fade, value: kind)
    }

    @ContentBuilder
    private func sections(_ screen: ProjectScreenState) -> some View {
        if wide {
            HStack(alignment: .top, spacing: 12) {
                VStack(spacing: 0) {
                    dock(sections: [.sessions, .tasks], selection: screen.shownSection) { screen.shownSection = $0 }
                    section(screen.shownSection == .conversation ? .sessions : screen.shownSection)
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                ProjectConversation(projectId: projectId)
                    .frame(width: min(480, max(340, width * 0.4)))
                    .clipShape(RoundedRectangle(cornerRadius: Radius.xl, style: .continuous))
                    .raised(Radius.xl, fill: theme.colors.sheet)
                    .padding(.bottom, 12)
            }
            .padding(.trailing, 12)
        } else {
            section(screen.section)
        }
    }

    private func section(_ section: ProjectSection) -> some View {
        ZStack {
            Group {
                switch section {
                case .conversation: ProjectConversation(projectId: projectId)
                case .tasks: ProjectTasks(projectId: projectId)
                case .sessions: ProjectSessions(projectId: projectId)
                }
            }
            .id(section)
            .transition(.asymmetric(
                insertion: .opacity.combined(with: .offset(y: theme.motion.reduced ? 0 : 6)),
                removal: .opacity,
            ))
        }
        .animation(theme.motion.snappy, value: section)
    }

    private func sectionPicker(_ screen: ProjectScreenState) -> some View {
        dock(sections: [.conversation, .tasks, .sessions], selection: screen.section) { screen.section = $0 }
    }

    private func dock(sections: [ProjectSection], selection: ProjectSection, select: @escaping (ProjectSection) -> Void) -> some View {
        let state = projects.view(projectId)
        let sessions = model.sessions.entries.count(where: { $0.projectId == projectId })
        let items = sections.map { section in
            switch section {
            case .conversation:
                DockItem(id: section.rawValue, title: String(localized: "Chat"), symbol: .chats,
                         count: state.unread)
            case .tasks:
                DockItem.projectTasks(id: section.rawValue, tasks: projects.snapshots[projectId]?.tasks ?? [], fresh: state.fresh.contains(.tasks))
            case .sessions:
                DockItem(id: section.rawValue, title: String(localized: "Sessions"), symbol: .terminal, count: sessions)
            }
        }
        return SectionDock(items: items, selection: selection.rawValue, identifier: "projects.section") { id in
            if let section = ProjectSection(rawValue: id) {
                select(section)
            }
        }
        .padding(.vertical, height == .compact ? 0 : 8)
        .frame(maxWidth: .infinity)
    }

    @ContentBuilder
    private func toolbar(_ screen: ProjectScreenState) -> some ToolbarContent {
        if let project = projects.project(projectId) {
            ToolbarItem(placement: .principal) {
                HStack(spacing: 12) {
                    Button { screen.showsInfo = true } label: { ProjectHeader(project: project) }
                        .buttonStyle(PressScaleStyle(scale: 0.97))
                        .accessibilityHint(Text("Shows the people and settings of this project"))
                        .accessibilityIdentifier("projects.header")
                    if !wide, height == .compact {
                        sectionPicker(screen).fixedSize()
                    }
                }
            }
            .sharedBackgroundVisibility(.hidden)
            ToolbarItem(placement: .topBarTrailing) {
                Button { screen.showsInfo = true } label: {
                    AvatarStack(people: members, size: 26, limit: 3)
                }
                .buttonStyle(PressScaleStyle())
                .accessibilityLabel(Text("Project members"))
                .accessibilityIdentifier("projects.members")
            }
            .sharedBackgroundVisibility(.hidden)
        }
    }

    private var members: [AvatarStack.Person] {
        (projects.details[projectId]?.members ?? []).map { member in
            AvatarStack.Person(id: member.userId, name: member.personName, isSelf: member.userId == projects.userId)
        }
    }

    private func open(_ url: URL) -> OpenURLAction.Result {
        guard let id = ProjectMentions.terminalId(in: url) else { return .systemAction }
        if model.sessions.session(id) != nil {
            openRoute(SessionRoute(sessionId: id))
        } else {
            model.notices.show(String(localized: "This session is not available."))
        }
        return .handled
    }

    private func finishLeaving() {
        if leaving {
            dismiss()
        }
    }
}

private struct ProjectHeader: View {
    @Environment(AppModel.self) private var model
    @Environment(\.theme) private var theme
    let project: ProjectEntry

    var body: some View {
        let people = model.projects.details[project.id]?.members.count
        let sessions = model.sessions.entries.count(where: { $0.projectId == project.id })
        HStack(spacing: 9) {
            ProjectSigil(key: project.id, size: 28)
            VStack(alignment: .leading, spacing: 1) {
                Text(project.name)
                    .appTextStyle(.headline)
                    .foregroundStyle(theme.colors.ink)
                    .lineLimit(1)
                ProjectFacts(people: people, sessions: sessions)
            }
        }
        .accessibilityElement(children: .combine)
    }
}
