import KodosiBridge
import KodosiDesign
import SwiftUI

struct ProjectContentView: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    let projectId: String
    let state: ProjectViewState
    let workspace: ProjectWorkspace

    var body: some View {
        Group {
            if workspace.shownSection == 0 {
                ProjectTerminals(projectId: projectId, state: state, workspace: workspace)
            } else if deps.projects.snapshots[projectId] == nil {
                if let failure = state.readFailure {
                    if !workspace.conversationVisible {
                        ProjectRecovery(message: failure) { Task { await deps.projects.read(projectId) } }
                    }
                } else {
                    ProjectSkeleton()
                }
            } else if workspace.shownSection == 1 {
                ProjectTasksView(projectId: projectId, state: state, workspace: workspace)
            } else {
                ProjectRepositoriesView(projectId: projectId, state: state, workspace: workspace)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .id(workspace.shownSection)
        .transition(.asymmetric(
            insertion: workspace.shownSection == 0 || theme.motion.reduced ? .identity : .opacity.combined(with: .offset(y: 6)),
            removal: .identity,
        ))
    }
}

private struct ProjectTerminals: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    @AppStorage(SummaryFirst.storageKey) private var summaryFirst = false
    @Namespace private var tab
    @Namespace private var keys
    let projectId: String
    let state: ProjectViewState
    @Bindable var workspace: ProjectWorkspace
    @State private var adding = false
    @State private var tabFrame: CGRect?
    @State private var stageFrame = CGRect.zero

    private nonisolated static let space = "project.terminals"

    private var sessions: [RuntimeSession] {
        deps.projectSessions(projectId)
    }

    private var mine: [RuntimeSession] {
        deps.listedSessions.filter { $0.isOwner && $0.projectId != projectId }
    }

    var body: some View {
        let sessions = sessions
        let current = sessions.first { $0.id == workspace.selectedTerminal && deps.workbench.stagedSessionIds.contains($0.id) }
        let friendOnly = deps.projects.friendOnly(in: projectId)
        VStack(spacing: 0) {
            if !friendOnly.isEmpty {
                VStack(spacing: 6) {
                    ForEach(friendOnly) { member in
                        FriendOnlyNote(name: member.personName, asked: deps.people.outgoing.contains { $0.userId == member.userId }) {
                            befriend(member)
                        }
                    }
                }
                .frame(maxWidth: 560).frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, 8).padding(.bottom, 8)
            }
            if !sessions.isEmpty {
                HStack(spacing: 0) {
                    ViewThatFits(in: .horizontal) {
                        tabs(sessions, current: current)
                        ScrollView(.horizontal) { tabs(sessions, current: current) }.scrollIndicators(.never)
                    }
                    .wellCapsule()
                    .fixedSize(horizontal: false, vertical: true)
                    Spacer(minLength: 0)
                }
                .padding(.horizontal, 8).padding(.bottom, 8)
                .animation(theme.motion.spring, value: sessions.map(\.id))
            }
            if let current {
                pair(current)
            } else if sessions.isEmpty {
                EmptyState(title: "No terminals here yet", message: "Add one. Your friends in the project get full control.") {
                    TerminalGhost()
                } actions: {
                    Button { deps.openLauncher(projectId: projectId) } label: { Label("New terminal", systemImage: "plus") }
                        .buttonStyle(.kodosi(.primary)).accessibilityIdentifier("project.terminal.new")
                    if !mine.isEmpty {
                        Menu {
                            ForEach(mine) { session in Button(session.name) { share(session) } }
                        } label: { Text("Share one of mine") }
                            .menuStyle(.button).buttonStyle(.kodosi(.secondary)).fixedSize()
                            .accessibilityIdentifier("project.terminal.share")
                    }
                }
            } else {
                ScrollView {
                    VStack(alignment: .leading, spacing: 14) {
                        Text("Open a terminal").appTextStyle(.title).foregroundStyle(theme.colors.ink)
                        LazyVGrid(columns: [GridItem(.adaptive(minimum: 230, maximum: 320), spacing: 12)], alignment: .leading, spacing: 12) {
                            ForEach(sessions) { session in
                                TerminalCard(session: session, rested: session.canOpen ? .awake : .asleep) {
                                    open(session)
                                } detail: {
                                    HStack(spacing: 4) {
                                        DeviceGlyph(label: session.hostLabel).font(scaled: 9, weight: .medium)
                                        SessionActivityText(session: session, fallback: session.hostLabel,
                                                            naming: session.leadingSummary(summaryFirst) != nil)
                                    }
                                } accessory: {
                                    if session.workingHelpers > 0 {
                                        HelperMarks(session: session).transition(AnyTransition.pop)
                                    }
                                    if let sign = deps.sign(of: session) {
                                        StatusSign(form: sign, size: 13).transition(AnyTransition.pop)
                                    }
                                    if !session.isOwner, let owner = session.ownerName {
                                        PersonAvatar(name: owner, key: session.ownerUserId, size: 20)
                                    }
                                }
                                .contextMenu { removeButton(session) }
                                .accessibilityIdentifier("project.terminal.card.\(AccessibilityIdentifier.token(session.id))")
                            }
                        }
                    }
                    .padding(24).frame(maxWidth: .infinity, alignment: .leading)
                }
            }
        }
        .coordinateSpace(.named(Self.space))
    }

    @ContentBuilder
    private func pair(_ current: RuntimeSession) -> some View {
        let open = workspace.showsCanvas && deps.canvas.showsSomething(current)
        CanvasStage(canvas: open ? current : nil, look: current.terminalLook, front: current.id, wide: $workspace.canvasWide,
                    width: $workspace.canvasWidth, tab: tabFrame?.offsetBy(dx: -stageFrame.minX, dy: -stageFrame.minY), always: true,
                    chat: deps.workbench.showsChat(current))
        {
            deps.canvas.closeCanvas(current.id)
            workspace.showsCanvas = false
            workspace.canvasWide = false
        } terminal: {
            SessionTileView(session: current, isFocused: false, projectEmbedded: true)
                .environment(\.terminalStageVisible, deps.workbench.section == .projects)
                .transformEnvironment(\.terminalInteractionEnabled) { $0 = $0 && interactive }
                .id(current.id)
                .transition(.identity)
                .terminalScope(current.terminalLook)
        }
        .onGeometryChange(for: CGRect.self) { $0.frame(in: .named(Self.space)) } action: { stageFrame = $0 }
        .padding([.horizontal, .bottom], 6)
        .environment(\.tileRadius, Radius.xl)
        .environment(\.canvasPlace, CanvasPlace(flight: keys, open: open ? current.id : nil) { session, section in
            deps.canvas.show(section, in: session)
            workspace.selectedTerminal = session.id
            workspace.showsCanvas = true
        })
    }

    private var interactive: Bool {
        let workbench = deps.workbench
        return workbench.section == .projects && workbench.detailsSessionId == nil && workbench.sharingSessionId == nil
            && !workbench.showsPalette && !workbench.showsHistory && !workbench.showsMachines && !workbench.showsNewProject && !deps.notes.raised
    }

    private func tabs(_ sessions: [RuntimeSession], current: RuntimeSession?) -> some View {
        HStack(spacing: 2) {
            ForEach(sessions) { session in
                tabChip(session, selected: current?.id == session.id).transition(AnyTransition.pop)
            }
            addMenu
        }
        .padding(3)
    }

    private func tabChip(_ session: RuntimeSession, selected: Bool) -> some View {
        Button { open(session) } label: {
            TabLabel(session: session, selected: selected)
                .modifier(TabScope(look: selected ? session.terminalLook : nil))
                .background {
                    if selected {
                        TabPill()
                            .terminalScope(session.terminalLook)
                            .matchedGeometryEffect(id: "tab", in: tab)
                            .onGeometryChange(for: CGRect.self) { $0.frame(in: .named(Self.space)) } action: { frame in
                                withAnimation(tabFrame == nil ? nil : theme.motion.snappy) { tabFrame = frame }
                            }
                    }
                }
                .contentShape(Capsule())
        }
        .buttonStyle(.plain)
        .help(session.folderName.map { String(localized: "\($0) on \(session.hostLabel)") } ?? session.hostLabel)
        .accessibilityAddTraits(selected ? .isSelected : [])
        .accessibilityIdentifier("project.terminal.\(AccessibilityIdentifier.token(session.id))")
        .contextMenu {
            Button("Details") { deps.workbench.detailsSessionId = session.id }
            if session.canControl, session.canOpen {
                Button("Open Browser") {
                    open(session)
                    workspace.showsCanvas = true
                    deps.openBrowser(of: session)
                }
                Button("Add a File…") {
                    open(session)
                    if deps.addFile(to: session) {
                        deps.canvas.show(.files, in: session)
                        workspace.showsCanvas = true
                    }
                }
            }
            if deps.workbench.stagedSessionIds.contains(session.id) {
                Button("Minimize") { deps.dismissSession(session.id) }
            }
            removeButton(session)
        }
    }

    @ContentBuilder
    private func removeButton(_ session: RuntimeSession) -> some View {
        if session.isOwner {
            Button("Remove from project") { remove(session) }
        }
    }

    private func remove(_ session: RuntimeSession) {
        Task {
            do {
                try await deps.removeFromProject(session)
            } catch { state.failure = error.localizedDescription }
        }
    }

    private var addMenu: some View {
        Button { adding.toggle() } label: {
            Image(systemName: "plus").font(.system(size: 11.5, weight: .bold)).foregroundStyle(theme.colors.inkMuted)
                .frame(width: 28, height: 28).contentShape(Circle())
        }
        .buttonStyle(PressScaleStyle(scale: 0.9))
        .help("Add a terminal").accessibilityLabel(Text("Add terminal")).accessibilityIdentifier("project.terminal.add")
        .kodosiPopover(isPresented: $adding, arrowEdge: .bottom, alignment: .leading) {
            VStack(alignment: .leading, spacing: 2) {
                PanelMenuRow(Text("New terminal"), icon: .symbol("plus"), identifier: "project.terminal.add.new") {
                    deps.openLauncher(projectId: projectId)
                }
                if !mine.isEmpty {
                    PanelMenuDivider()
                    PanelMenuHeader(title: "Share one of mine")
                    ForEach(mine) { session in
                        PanelMenuRow(Text(session.name), icon: .agent(AgentKind(program: session.program)),
                                     identifier: "project.terminal.add.\(AccessibilityIdentifier.token(session.id))")
                        {
                            share(session)
                        }
                    }
                }
            }
            .padding(6).panelMenuWidth(220)
        }
    }

    private func open(_ session: RuntimeSession) {
        withAnimation(theme.motion.snappy) {
            workspace.selectedTerminal = session.id
        }
        deps.activateSession(session.id, inProject: projectId)
    }

    private func befriend(_ member: ProjectMemberEntry) {
        if let request = deps.people.incoming.first(where: { $0.userId == member.userId }) {
            deps.people.accept(request)
            return
        }
        Task {
            do {
                try await deps.people.add(member.handle)
            } catch RuntimeError.refused {
            } catch {
                state.failure = error.localizedDescription
            }
        }
    }

    private func share(_ session: RuntimeSession) {
        Task {
            do {
                try await deps.mutateSession("session.attachProject", session: session, fields: ["projectId": .string(projectId)])
                workspace.shownSection = 0; deps.activateSession(session.id, inProject: projectId)
            } catch RuntimeError.refused {
            } catch {
                state.failure = error.localizedDescription
            }
        }
    }
}

private struct TabLabel: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    let session: RuntimeSession
    let selected: Bool

    var body: some View {
        HStack(spacing: 7) {
            AgentMark(session: session, size: 18, activity: session.mark(rested: selected ? .awake : .asleep))
            Text(session.name).appTextStyle(.footnote).fontWeight(.medium).lineLimit(1)
                .foregroundStyle(selected ? theme.colors.ink : theme.colors.inkMuted)
            if !session.isOwner, let owner = session.ownerName {
                PersonAvatar(name: owner, key: session.ownerUserId, size: 15)
            }
            if session.workingHelpers > 0 {
                HelperMarks(session: session).transition(AnyTransition.pop)
            }
            if let sign = deps.sign(of: session) {
                StatusSign(form: sign, size: 10).transition(AnyTransition.pop)
            } else if session.isTroubled {
                Circle().fill(theme.colors.caution).frame(width: 5, height: 5)
            }
        }
        .padding(.leading, 6).padding(.trailing, 11).frame(height: 28)
    }
}

private struct TabPill: View {
    @Environment(\.theme) private var theme

    var body: some View {
        Capsule().fill(theme.colors.band)
    }
}

private struct TabScope: ViewModifier {
    let look: TerminalLook?

    func body(content: Content) -> some View {
        if let look {
            content.terminalScope(look)
        } else {
            content
        }
    }
}
