import KodosiBridge
import KodosiDesign
import SwiftUI

struct ProjectConversation: View {
    @Environment(AppModel.self) private var model
    @Environment(\.theme) private var theme
    @Environment(\.onScreen) private var onScreen
    @Environment(\.scenePhase) private var scenePhase
    let projectId: String
    @State private var position = ScrollPosition(idType: String.self, edge: .bottom)
    @State private var touching = false
    @State private var snapScheduled = false
    @State private var restoringEarlier = false

    private var projects: ProjectStore {
        model.projects
    }

    private var targets: [ProjectMention] {
        ProjectMentions.targets(
            members: projects.details[projectId]?.members ?? [],
            sessions: model.sessions.entries.filter { $0.projectId == projectId },
            userId: projects.userId,
        )
    }

    var body: some View {
        let state = projects.view(projectId)
        let targets = targets
        Group {
            if let snapshot = projects.snapshots[projectId] {
                transcript(snapshot, state: state, targets: targets)
                    .safeAreaInset(edge: .bottom) { ProjectComposer(projectId: projectId, targets: targets) }
            } else if !state.loading, state.readFailure != nil || state.readAttempted {
                ProjectRecovery(message: state.readFailure ?? "") { Task { await projects.read(projectId) } }
            } else {
                ProjectSkeleton()
            }
        }
        .showsProjectPart(.conversation, of: state)
        .onAppear {
            guard !state.followsLatest else { return }
            guard let reading = state.readingMessage, projects.snapshots[projectId]?.messages.contains(where: { $0.id == reading }) == true else {
                state.followsLatest = true
                return
            }
            position.scrollTo(id: reading, anchor: .top)
        }
        .onDisappear {
            restoringEarlier = false
            state.readingMessage = state.followsLatest ? nil : position.viewID(type: String.self)
        }
    }

    private func transcript(_ snapshot: ProjectSnapshot, state: ProjectViewState, targets: [ProjectMention]) -> some View {
        let messages = state.displayedMessages(snapshot.messages)
        let pending = state.pendingPost?.id
        let unread = state.unread
        return ScrollView {
            if messages.isEmpty {
                welcome().frame(maxWidth: .infinity)
            }
            LazyVStack(alignment: .leading, spacing: 0) {
                if snapshot.hasOlder, let first = snapshot.messages.first {
                    ProjectEarlierKey(loading: state.loading, identifier: "projects.messages.earlier") {
                        state.followsLatest = false
                        restoringEarlier = true
                        Task {
                            defer { restoringEarlier = false }
                            guard await projects.readEarlier(projectId, before: first), restoringEarlier, !touching else { return }
                            withTransaction(\.disablesAnimations, true) {
                                position.scrollTo(id: first.id, anchor: .top)
                            }
                        }
                    }
                    .padding(.bottom, 8)
                } else if snapshot.historyTrimmed, !messages.isEmpty {
                    ProjectTrimmedNote().padding(.bottom, 8)
                }
                ForEach(messages.enumerated(), id: \.element.id) { index, message in
                    ProjectMessageRow(
                        projectId: projectId,
                        message: message,
                        pending: message.id == pending,
                        previous: index > 0 ? messages[index - 1] : nil,
                        next: index + 1 < messages.count ? messages[index + 1] : nil,
                        targets: targets,
                    )
                }
            }
            .scrollTargetLayout()
            .padding(.horizontal, 14)
            .padding(.top, messages.isEmpty ? 0 : 12)
            .padding(.bottom, messages.isEmpty ? 0 : 8)
            .frame(maxWidth: 760)
            .frame(maxWidth: .infinity)
        }
        .scrollPosition($position)
        .defaultScrollAnchor(.bottom, for: .initialOffset)
        .defaultScrollAnchor(messages.isEmpty ? .center : nil, for: .alignment)
        .scrollDismissesKeyboard(.interactively)
        .onScrollPhaseChange { _, phase in
            touching = phase == .tracking || phase == .interacting || phase == .decelerating
            if touching { restoringEarlier = false }
        }
        .onScrollGeometryChange(for: ScrollGeometry.self) { $0 } action: { old, new in
            let visible = max(0, new.containerSize.height - new.contentInsets.top - new.contentInsets.bottom)
            let end = max(0, new.contentSize.height - visible)
            let offset = new.contentOffset.y + new.contentInsets.top
            let sizeChanged = new.contentSize != old.contentSize
                || new.containerSize != old.containerSize
                || new.contentInsets != old.contentInsets
            if touching, old.contentOffset.y - new.contentOffset.y > 0.5 {
                if state.followsLatest {
                    state.followsLatest = false
                }
            } else if sizeChanged {
                if state.followsLatest, !touching, abs(offset - end) > 0.5 {
                    scheduleSnap(state: state)
                }
            } else if position.isPositionedByUser, offset >= end - 40, new.contentOffset.y >= old.contentOffset.y {
                if !state.followsLatest {
                    state.followsLatest = true
                }
            }
        }
        .onChange(of: onScreen) { _, shown in
            if shown, state.followsLatest, !touching, !messages.isEmpty {
                scheduleSnap(state: state)
            }
        }
        .onChange(of: scenePhase) { _, phase in
            if phase == .active, onScreen, state.followsLatest, !touching, !messages.isEmpty {
                scheduleSnap(state: state)
            }
        }
        .onChange(of: messages.last?.id) { _, _ in
            if state.sending {
                withTransaction(\.disablesAnimations, true) { position.scrollTo(edge: .bottom) }
            } else if state.followsLatest, !touching {
                withAnimation(theme.motion.soft) { position.scrollTo(edge: .bottom) }
            }
        }
        .overlay(alignment: .bottom) {
            ZStack {
                if !state.followsLatest, !messages.isEmpty {
                    ProjectLatestKey(unread: unread, identifier: "projects.messages.latest") {
                        restoringEarlier = false
                        state.followsLatest = true
                        withAnimation(theme.motion.soft) { position.scrollTo(edge: .bottom) }
                    }
                    .padding(.bottom, 10)
                    .transition(.move(edge: .bottom).combined(with: .opacity))
                }
            }
            .animation(theme.motion.spring, value: state.followsLatest)
            .animation(theme.motion.snappy, value: unread)
        }
    }

    private func scheduleSnap(state: ProjectViewState) {
        guard !snapScheduled else { return }
        snapScheduled = true
        Task { @MainActor in
            snapScheduled = false
            guard state.followsLatest, !touching else { return }
            withTransaction(\.disablesAnimations, true) { position.scrollTo(edge: .bottom) }
        }
    }

    private func welcome() -> some View {
        let screen = model.projectScreen(projectId)
        var steps: [ProjectWelcome.Step] = []
        if projects.isOwner(of: projectId) {
            steps.append(ProjectWelcome.Step(
                title: "Invite people", symbol: .personAdd, tint: TileTint.blue,
                done: (projects.details[projectId]?.members.count ?? 0) > 1,
            ) { screen.showsInfo = true })
        }
        steps.append(ProjectWelcome.Step(
            title: "Add a session", symbol: .terminal, tint: TileTint.graphite,
            done: model.sessions.entries.contains { $0.projectId == projectId },
        ) { show(.sessions, in: screen) })
        steps.append(ProjectWelcome.Step(
            title: "Put up a task", symbol: .tasks, tint: TileTint.orange,
            done: !(projects.snapshots[projectId]?.tasks.isEmpty ?? true),
        ) { show(.tasks, in: screen) })
        return ProjectWelcome(name: projects.project(projectId)?.name ?? "", key: projectId, steps: steps)
    }

    private func show(_ section: ProjectSection, in screen: ProjectScreenState) {
        screen.section = section
        screen.shownSection = section
    }
}
