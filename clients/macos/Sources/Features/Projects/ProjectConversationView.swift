import KodosiBridge
import KodosiDesign
import KodosiLinks
import SwiftUI

struct ProjectConversationView: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    let projectId: String
    let detail: ProjectDetail
    @Bindable var state: ProjectViewState
    let workspace: ProjectWorkspace
    @State private var copied = false
    @State private var confirmingClear = false
    @State private var position = ScrollPosition(idType: String.self, edge: .bottom)
    @State private var touching = false
    @State private var restoringEarlier = false

    private var messages: [ProjectMessage] {
        deps.projects.snapshots[projectId]?.messages ?? []
    }

    private var targets: [ProjectMention] {
        ProjectMentions.targets(members: detail.members, sessions: deps.projectSessions(projectId), userId: deps.account.userId)
    }

    var body: some View {
        let targets = targets
        VStack(spacing: 0) {
            HStack(spacing: 8) {
                Text("Chat").appTextStyle(.subhead).foregroundStyle(theme.colors.ink)
                Spacer()
                Button(action: copyInvite) {
                    Label(copied ? String(localized: "Copied. Paste it to your agent") : String(localized: "Bring an agent"),
                          icon: copied ? .check : .agent)
                        .contentTransition(.symbolEffect(.replace))
                }
                .buttonStyle(.kodosi(copied ? .tinted : .ghost, size: .small))
                .help("Copy an invite that tells an agent how to join this project")
                .accessibilityLabel(Text("Copy agent instructions")).accessibilityIdentifier("project.agent.instructions")
                .onHover { inside in
                    if !inside {
                        copied = false
                    }
                }
                Menu {
                    Button("Clear chat…", role: .destructive) { confirmingClear = true }
                        .disabled(messages.isEmpty)
                } label: {
                    Image(icon: .more).font(.system(size: 12, weight: .semibold)).foregroundStyle(theme.colors.inkMuted)
                        .frame(width: 26, height: 26).contentShape(Circle())
                }
                .menuStyle(.button).buttonStyle(.plain).menuIndicator(.hidden).fixedSize()
                .help("Chat options")
                .accessibilityLabel(Text("Chat options"))
                .accessibilityIdentifier("project.conversation.options")
            }
            .padding(.leading, 16).padding(.trailing, 8).frame(height: 46)
            if deps.projects.snapshots[projectId] == nil {
                if !state.loading, state.readFailure != nil || state.readAttempted {
                    ProjectRecovery(message: state.readFailure ?? "") { Task { await deps.projects.read(projectId) } }
                } else {
                    ProjectSkeleton()
                }
            } else {
                transcript(targets)
                ProjectComposer(projectId: projectId, state: state, targets: targets)
            }
        }
        .raised(Radius.xl, fill: theme.colors.sheet)
        .showsProjectPart(.conversation, of: state)
        .confirmationDialog("Clear the chat for you?", isPresented: $confirmingClear, titleVisibility: .visible) {
            Button("Clear chat", role: .destructive, action: clear)
        } message: { Text("The messages up to now disappear from all your devices. Everyone else keeps them.") }
        .animation(theme.motion.snappy, value: copied)
        .environment(\.openURL, OpenURLAction { url in
            guard let id = ProjectMentions.terminalId(in: url) else {
                return ExternalOpen.openIfIsolated(url) ? .handled : .systemAction
            }
            if deps.session(id) != nil {
                workspace.shownSection = 0
                workspace.selectedTerminal = id
                deps.activateSession(id, inProject: projectId)
            }
            return .handled
        })
    }

    private func transcript(_ targets: [ProjectMention]) -> some View {
        let messages = state.displayedMessages(messages)
        let pending = state.pendingPost?.id
        return SteadyScrollView {
            LazyVStack(alignment: .leading, spacing: 0) {
                if let snapshot = deps.projects.snapshots[projectId], snapshot.hasOlder, let first = snapshot.messages.first {
                    ProjectEarlierKey(loading: state.loading, identifier: "project.messages.earlier") {
                        state.followsLatest = false
                        restoringEarlier = true
                        Task {
                            defer { restoringEarlier = false }
                            guard await deps.projects.readEarlier(projectId, before: first), restoringEarlier else { return }
                            withTransaction(\.disablesAnimations, true) {
                                position.scrollTo(id: first.id, anchor: .top)
                            }
                        }
                    }
                    .padding(.bottom, 10)
                } else if deps.projects.snapshots[projectId]?.historyTrimmed == true, !messages.isEmpty {
                    ProjectTrimmedNote().padding(.bottom, 10)
                }
                ForEach(messages.enumerated(), id: \.element.id) { index, message in
                    let previous = index > 0 ? messages[index - 1] : nil
                    ProjectMessageRow(
                        projectId: projectId, message: message, pending: message.id == pending, previous: previous,
                        targets: targets, state: state, workspace: workspace,
                    )
                    .id(message.id)
                }
            }
            .scrollTargetLayout().padding(.horizontal, 14).padding(.vertical, 10)
        }
        .defaultScrollAnchor(.bottom, for: .initialOffset)
        .defaultScrollAnchor(state.followsLatest ? .bottom : nil, for: .sizeChanges)
        .scrollPosition($position)
        .onAppear {
            guard !state.followsLatest else { return }
            guard let reading = state.readingMessage, messages.contains(where: { $0.id == reading }) else {
                state.followsLatest = true
                return
            }
            position.scrollTo(id: reading, anchor: .top)
        }
        .onDisappear {
            restoringEarlier = false
            state.readingMessage = state.followsLatest ? nil : position.viewID(type: String.self)
        }
        .onScrollPhaseChange { _, phase in
            touching = phase == .tracking || phase == .interacting || phase == .decelerating
            if touching { restoringEarlier = false }
        }
        .onScrollGeometryChange(for: ScrollGeometry.self) { $0 } action: { old, new in
            // Scrollbar drags and wheel notches can move the viewport without a scroll phase.
            let delta = new.contentOffset.y - old.contentOffset.y
            guard abs(delta) > 0.5 else { return }
            let sameViewport = new.containerSize == old.containerSize && new.contentInsets == old.contentInsets
            guard touching || (sameViewport && (position.isPositionedByUser || new.contentSize == old.contentSize)) else { return }
            if restoringEarlier { restoringEarlier = false }
            let latest = new.visibleRect.maxY >= new.contentSize.height - 36
            if latest != state.followsLatest, latest == (delta > 0) {
                state.followsLatest = latest
            }
        }
        .overlay {
            if messages.isEmpty {
                ProjectWelcome(name: detail.project.name, key: projectId, steps: [
                    ProjectWelcome.Step(title: "Invite people", symbol: .personAdd, tint: TileTint.blue,
                                        done: detail.members.count > 1) { workspace.peopleVisible = true },
                    ProjectWelcome.Step(title: "Add a session", symbol: .terminal, tint: TileTint.graphite,
                                        done: !deps.projectSessions(projectId).isEmpty) { deps.openLauncher(projectId: projectId) },
                    ProjectWelcome.Step(title: copied ? "Copied. Paste it to your agent" : "Bring an agent in", symbol: .agent,
                                        tint: TileTint.orange, done: copied, action: copyInvite),
                ])
            }
        }
        .overlay(alignment: .bottom) {
            ZStack {
                if !state.followsLatest {
                    ProjectLatestKey(unread: state.unread, identifier: "project.messages.latest") {
                        restoringEarlier = false
                        state.followsLatest = true
                        withAnimation(theme.motion.soft) { position.scrollTo(edge: .bottom) }
                    }
                    .padding(10)
                    .transition(.move(edge: .bottom).combined(with: .opacity))
                }
            }
            .animation(theme.motion.spring, value: state.followsLatest)
        }
        .onChange(of: messages.last?.id) { _, _ in
            guard state.followsLatest else { return }
            if state.sending || state.returnedPost != nil || state.failure != nil {
                withTransaction(\.disablesAnimations, true) { position.scrollTo(edge: .bottom) }
            } else {
                withAnimation(theme.motion.soft) { position.scrollTo(edge: .bottom) }
            }
        }
    }

    private func clear() {
        Task {
            do {
                try await deps.projects.clearConversation(projectId)
            } catch { state.failure = error.localizedDescription }
        }
    }

    private func copyInvite() {
        let path = (Bundle.main.executablePath ?? "kodosi").replacingOccurrences(of: "'", with: "'\"'\"'")
        deps.copyText("""
        Read `'\(path)' skill`, then use \
        `'\(path)' --json project --project \(projectId) context`.
        Use this executable for the skill's kodosi commands. You can read and post updates, \
        create and pick up tasks, and share results for this work.
        """)
        copied = true
    }
}
