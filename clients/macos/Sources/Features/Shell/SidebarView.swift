import KodosiBridge
import KodosiDesign
import SwiftUI
import UserNotifications

enum SidebarSelection: Hashable {
    case project(String)
    case session(String)
    case people
    case settings
    case none
}

struct SidebarView: View {
    let limit: CGFloat
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    @Environment(\.onScreen) private var onScreen
    @Environment(\.scenePhase) private var scenePhase
    @Namespace private var pill
    @Namespace private var fold
    @State private var frames = FoldFrames()
    @State private var moving: Set<FoldMark> = []
    @State private var pointer = SidebarPointer()
    @State private var collapsedFolders: Set<String> = []
    @State private var collapsedComputers: Set<String> = []

    private var selection: SidebarSelection {
        let workbench = deps.workbench
        switch workbench.section {
        case .sessions: return workbench.selectedSessionId.map(SidebarSelection.session) ?? .none
        case .projects: return workbench.selectedProjectId.map(SidebarSelection.project) ?? .none
        case .people: return .people
        case .settings: return .settings
        }
    }

    private var shouldEndDictation: Bool {
        let phase = deps.dosiDictation.phase
        guard phase != .off else { return false }
        return !deps.workbench.dosiOpen || deps.workbench.sidebarCollapsed || !onScreen || deps.notesFront
            || scenePhase == .background || (scenePhase == .inactive && phase == .listening)
    }

    var body: some View {
        let workbench = deps.workbench
        ZStack(alignment: .topLeading) {
            if workbench.sidebarCollapsed {
                SidebarRail(selection: selection, pill: pill).frame(width: Metrics.sidebarRailWidth).leaving(theme)
            } else {
                VStack(spacing: 0) {
                    HStack(spacing: 2) {
                        Color.clear.frame(maxWidth: .infinity).titleBarGap()
                        IconButton(title: "Go to…", symbol: .search, identifier: "sidebar.palette") {
                            workbench.showsPalette = true
                        }
                        IconButton(title: "Hide sidebar", symbol: .sidebar, identifier: "sidebar.toggle") {
                            workbench.sidebarCollapsed.toggle()
                        }
                    }
                    .frame(height: Metrics.titleBarHeight).padding(.trailing, 8)
                    header
                    let dosiWidth = min(workbench.dosiWidth, limit)
                    let expandedWidth = min(workbench.sidebarWidth, limit)
                    if workbench.dosiOpen {
                        DosiPanel().frame(width: dosiWidth).leaving(theme)
                    } else {
                        expanded.frame(width: expandedWidth).leaving(theme)
                    }
                }
                .frame(width: min(workbench.dosiOpen ? workbench.dosiWidth : workbench.sidebarWidth, limit), alignment: .leading)
                .leaving(theme)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .clipped()
        .overlay(alignment: .topLeading) {
            if !theme.motion.reduced {
                FoldFlights(place: workbench.foldPlace, moving: $moving)
            }
        }
        .coordinateSpace(.named(FoldFrames.space))
        .onContinuousHover(coordinateSpace: .named(FoldFrames.space)) { phase in
            switch phase {
            case let .active(location): pointer.location = location
            case .ended: pointer.location = nil
            }
        }
        .environment(\.sidebarFold, fold)
        .environment(\.sidebarFrames, frames)
        .environment(\.sidebarPointer, pointer)
        .environment(\.sidebarFolding, theme.motion.reduced ? [] : moving)
        .onChange(of: shouldEndDictation) { _, shouldEnd in
            if shouldEnd {
                deps.dosiDictation.end()
            }
        }
        .onDisappear { deps.dosiDictation.end() }
        .animation(theme.motion.soft, value: workbench.dosiOpen)
        .animation(theme.motion.soft, value: workbench.sidebarCollapsed)
        .animation(theme.motion.select, value: selection)
        .animation(theme.motion.spring, value: deps.listedSessions.map(\.id))
        .animation(theme.motion.spring, value: deps.projects.invitations.map(\.id))
        .animation(theme.motion.spring, value: deps.projects.entries.map(\.id))
        .animation(theme.motion.spring, value: deps.listedSessions.map(\.unseen))
    }

    private var header: some View {
        HStack(spacing: 8) {
            if deps.workbench.dosiOpen {
                DosiBackButton().transition(Self.back(theme))
            }
            KodosiWordmark(size: 16)
            Spacer(minLength: 8)
            if deps.workbench.dosiOpen, deps.canAskDosi || (deps.listener.busy && deps.listener.target == nil) {
                MeetingKey().transition(Self.back(theme))
            }
            if deps.workbench.dosiOpen, deps.dosiCanvas != nil {
                DosiCanvasKey().transition(Self.back(theme))
            }
            if deps.workbench.dosiOpen, deps.dosi.hasItems {
                DosiNewChatButton().transition(Self.back(theme))
            }
        }
        .frame(height: 30)
        .padding(.leading, deps.workbench.dosiOpen ? 10 : 14).padding(.trailing, 8).padding(.top, 4)
    }

    private static func back(_ theme: AppTheme) -> AnyTransition {
        guard !theme.motion.reduced else { return .identity }
        return .asymmetric(
            insertion: AnyTransition.pop.animation(theme.motion.snappy),
            removal: AnyTransition.pop.animation(theme.motion.fade),
        )
    }

    private var expanded: some View {
        VStack(spacing: 0) {
            HStack(spacing: 8) {
                NewSessionButton()
                StageLayoutSwitch()
            }
            .padding(.horizontal, 12).padding(.top, 10).padding(.bottom, 6)
            SteadyScrollView {
                let listing = deps.sidebarListing
                VStack(alignment: .leading, spacing: 16) {
                    projects
                    if !listing.unreads.isEmpty {
                        VStack(alignment: .leading, spacing: 2) {
                            SidebarSectionHeader(title: "Unreads", identifier: "sidebar.unreads")
                            ForEach(listing.unreads) { session in
                                SidebarSessionRow(session: session, selected: selection == .session(session.id), pill: pill)
                                    .transition(AnyTransition.rise)
                            }
                        }
                    }
                    if listing.unreads.isEmpty || !listing.pinned.isEmpty || !listing.computers.isEmpty {
                        terminals(listing)
                    }
                }
                .padding(.horizontal, 8).padding(.vertical, 8)
            }
            .scrollIndicators(.never)
            .onGeometryChange(for: CGRect.self) { $0.frame(in: .named(FoldFrames.space)) } action: { frames.views[.row] = $0 }
            if deps.workbench.dosiOn {
                SidebarDosiRow().padding(.horizontal, 8).padding(.top, 6)
            }
            footer
        }
    }

    private var projects: some View {
        let foldable = !deps.projects.entries.isEmpty || !deps.projects.invitations.isEmpty
        let collapsed = foldable && deps.workbench.projectsCollapsed
        let unread = collapsed && (!deps.projects.invitations.isEmpty || deps.projects.entries.contains(where: \.unread))
        let waitingSign: StatusSign.Form? = collapsed && !unread
            ? deps.sessions.first { $0.projectId != nil && $0.status != .closing && $0.needsUser }?.sign(unseen: false)
            : nil
        return VStack(alignment: .leading, spacing: 2) {
            SidebarSectionHeader(
                title: "Projects", identifier: "sidebar.projects", collapsed: foldable ? collapsed : nil,
                open: foldable ? {
                    withAnimation(theme.motion.spring) {
                        deps.workbench.projectsCollapsed.toggle()
                    }
                } : nil,
            ) {
                if collapsed {
                    FoldMarks(items: deps.projects.entries, unread: unread, sign: waitingSign) { ProjectSigil(key: $0.id, size: 13) }
                }
            } accessory: {
                IconButton(title: "New project", symbol: .add, identifier: "projects.create", size: 22) {
                    if deps.account.isReady {
                        deps.workbench.showsNewProject = true
                    } else {
                        deps.beginSignIn()
                    }
                }
                .disabled(deps.account.signingIn)
            }
            .animation(theme.motion.snappy, value: unread)
            .animation(theme.motion.snappy, value: waitingSign)
            .background(alignment: .leading) {
                if collapsed {
                    projectFoldMarks(deps.projects.entries)
                }
            }
            if !collapsed {
                ForEach(deps.projects.invitations) { invitation in
                    SidebarInvitationRow(invitation: invitation).transition(AnyTransition.rise)
                }
                ForEach(deps.projects.entries) { project in
                    SidebarProjectRow(project: project, selected: selection == .project(project.id), pill: pill)
                        .transition(AnyTransition.rise)
                }
                if deps.projects.listTruncated {
                    Text("More projects exist. Use Go to… to find them.").appTextStyle(.caption)
                        .foregroundStyle(theme.colors.inkFaint).padding(.horizontal, 10).padding(.top, 2)
                        .accessibilityLabel(Text("Some projects are not shown"))
                        .transition(AnyTransition.rise)
                }
            }
        }
    }

    private func terminals(_ listing: SessionListing) -> some View {
        let pinned = listing.pinned
        let computers = listing.computers
        let titled = computers.contains { $0.computer != nil }
        return VStack(alignment: .leading, spacing: 2) {
            if !titled {
                SidebarSectionHeader(title: "Sessions", identifier: "sidebar.terminals") {
                    deps.workbench.section = .sessions
                }
            }
            if !pinned.isEmpty {
                SidebarPinnedHeader()
                ArrangedRows(sessions: pinned, arrange: deps.workbench.arrangePins) { session in
                    SidebarSessionRow(session: session, selected: selection == .session(session.id), pill: pill)
                }
                .transition(AnyTransition.rise)
            }
            ForEach(computers) { computer in
                let collapsed = titled && collapsedComputers.contains(computer.id)
                if titled {
                    SidebarComputerHeader(group: computer, collapsed: collapsed, first: computer.id == computers.first?.id && pinned.isEmpty) {
                        withAnimation(theme.motion.spring) {
                            collapsedComputers.formSymmetricDifference([computer.id])
                        }
                    }
                    .background(alignment: .leading) {
                        if collapsed {
                            foldMarks(computer.sessions)
                        }
                    }
                }
                if !collapsed {
                    ArrangedFolders(
                        computerId: computer.id,
                        folders: computer.folders,
                        collapsed: collapsedFolders,
                        arrangeFolders: deps.workbench.arrangeFolders,
                        arrangeSessions: deps.arrange,
                    ) { group, isFirst in
                        folderHeader(group, computerId: computer.id, reorderable: computer.folders.count { $0.directory != nil } > 1, underCaption: titled && isFirst)
                    } row: { session in
                        SidebarSessionRow(session: session, selected: selection == .session(session.id), pill: pill, showsOwner: false)
                    }
                }
            }
        }
    }

    @ContentBuilder
    private func folderHeader(_ group: SessionFolderGroup, computerId: String, reorderable: Bool, underCaption: Bool) -> some View {
        if group.directory != nil {
            let collapsed = collapsedFolders.contains(group.id)
            SidebarFolderHeader(group: group, collapsed: collapsed, underCaption: underCaption) {
                withAnimation(theme.motion.spring) {
                    collapsedFolders.formSymmetricDifference([group.id])
                }
            }
            .folderDrag(group, computerId: computerId, when: reorderable)
            .background(alignment: .leading) {
                if collapsed {
                    foldMarks(group.sessions)
                }
            }
        }
    }

    private func projectFoldMarks(_ projects: [ProjectEntry]) -> some View {
        ZStack {
            ForEach(projects) { project in
                Color.clear.frame(width: 22, height: 22).fold(.project(project.id), at: .row, tucked: true)
            }
        }
        .frame(width: 13)
        .padding(.leading, SidebarIndent.header)
    }

    private func foldMarks(_ sessions: [RuntimeSession]) -> some View {
        ZStack {
            ForEach(sessions) { session in
                Color.clear.frame(width: 22, height: 22).fold(.session(session.id), at: .row)
            }
        }
        .frame(width: 13)
        .padding(.leading, SidebarIndent.header)
    }

    private var footer: some View {
        let signedIn = deps.signInPrompt == nil
        return VStack(spacing: 2) {
            if scenePhase == .active, !deps.notesFront, let id = deps.frontSessionId, let session = deps.session(id),
               session.agent.isAgent, session.working || session.waiting != nil
            {
                NotificationOffer()
            }
            if deps.updater.waiting {
                SidebarNavRow(title: "Restart to Update", symbol: .download, identifier: "sidebar.update",
                              badge: 0, selected: false, pill: pill,
                              tint: deps.updater.critical ? theme.colors.caution : theme.colors.accentStrong)
                {
                    deps.updater.restart()
                }
                .disabled(!deps.updater.canAct)
                .padding(.horizontal, 8)
            }
            HStack(spacing: signedIn ? 4 : 8) {
                AccountCapsule()
                SidebarMenu(selected: selection == .people || selection == .settings, wide: signedIn)
            }
            .padding(.leading, signedIn ? 7 : 12).padding(.trailing, 12)
            .padding(.top, 6)
        }
        .padding(.top, 2).padding(.bottom, Metrics.frameInset)
    }
}

struct NotificationOffer: View {
    @Environment(AppDependencies.self) private var deps
    @AppStorage("notifications.offerDismissed") private var dismissed = false
    @State private var status: UNAuthorizationStatus?

    var body: some View {
        if !dismissed {
            VStack(spacing: 0) {
                if status == .notDetermined || status == .denied {
                    HStack(spacing: 4) {
                        Button(action: enable) {
                            Label(status == .denied ? "Notifications off" : "Notify me", icon: .bell)
                                .frame(maxWidth: .infinity, alignment: .leading)
                        }
                        .buttonStyle(.kodosi(.secondary, size: .small))
                        .tip(status == .denied ? "Open System Settings" : "When an agent needs you, finishes or fails")
                        .accessibilityIdentifier("sidebar.notifications")
                        IconButton(title: "Dismiss", symbol: .close, identifier: "sidebar.notifications.dismiss", size: 22) {
                            dismissed = true
                        }
                    }
                    .padding(.horizontal, 12).padding(.vertical, 4)
                }
            }
            .task { status = await deps.sessionNotifications.authorizationStatus() }
        }
    }

    private func enable() {
        if status == .denied {
            Privacy.openNotifications()
            return
        }
        guard status == .notDetermined, !dismissed else { return }
        dismissed = true
        Task {
            do {
                _ = try await deps.sessionNotifications.requestAuthorization()
            } catch {
                dismissed = false
                deps.errorMessage = error.localizedDescription
            }
        }
    }
}

struct SidebarSectionHeader<Trail: View, Accessory: View>: View {
    @Environment(\.theme) private var theme
    @State private var hovered = false
    let title: LocalizedStringKey
    let identifier: String
    var collapsed: Bool?
    let open: (() -> Void)?
    @ContentBuilder let trail: () -> Trail
    @ContentBuilder let accessory: () -> Accessory

    var body: some View {
        HStack(spacing: 4) {
            if let open {
                Button(action: open) { label }
                    .buttonStyle(.plain)
                    .onHover { hovered = $0 }
                    .onDisappear { hovered = false }
                    .animation(theme.motion.hover, value: hovered)
                    .accessibilityAddTraits(.isHeader)
                    .accessibilityValue(collapsed.map { Text($0 ? "Collapsed" : "Expanded") } ?? Text(verbatim: ""))
                    .accessibilityIdentifier(identifier)
            } else {
                label
                    .accessibilityAddTraits(.isHeader)
                    .accessibilityIdentifier(identifier)
            }
            accessory()
        }
    }

    private var label: some View {
        HStack(spacing: 6) {
            Text(title).appTextStyle(.footnote).fontWeight(.semibold)
                .foregroundStyle(open != nil && hovered ? theme.colors.ink : theme.colors.inkMuted)
            if let collapsed {
                FoldTriangle(collapsed: collapsed)
            }
            Spacer(minLength: 4)
            trail()
        }
        .padding(.leading, SidebarIndent.header).frame(height: 26).contentShape(Rectangle())
    }
}

extension SidebarSectionHeader where Trail == EmptyView, Accessory == EmptyView {
    init(title: LocalizedStringKey, identifier: String, open: (() -> Void)? = nil) {
        self.init(title: title, identifier: identifier, open: open, trail: { EmptyView() }, accessory: { EmptyView() })
    }
}

struct NewSessionButton: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    @State private var hovered = false

    var body: some View {
        let shortcut = deps.settings.shortcuts.keys(for: .newTerminal).first?.label ?? ""
        Button { deps.openLauncher() } label: {
            ViewThatFits(in: .horizontal) {
                if !shortcut.isEmpty {
                    HStack(spacing: 7) {
                        Image(icon: .add).font(scaled: 12, weight: .bold)
                        Text("New").fixedSize()
                        Spacer(minLength: 6)
                        Text(verbatim: shortcut)
                            .appTextStyle(.caption)
                            .opacity(hovered ? 0.6 : 0)
                            .fixedSize()
                    }
                }
                HStack(spacing: 7) {
                    Image(icon: .add).font(scaled: 12, weight: .bold)
                    Text("New").fixedSize()
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                Image(icon: .add).font(scaled: 12, weight: .bold)
                    .frame(maxWidth: .infinity)
            }
            .frame(height: 34).contentShape(Rectangle())
        }
        .buttonStyle(.kodosi(.primary))
        .onHover { hovered = $0 }
        .animation(theme.motion.hover, value: hovered)
        .fold(FoldPart.newTerminal)
        .accessibilityIdentifier("sidebar.newSession")
    }
}

struct StageLayoutSwitch: View {
    @Environment(AppDependencies.self) private var deps

    private var layout: Binding<WorkbenchState.StageLayout> {
        Binding {
            deps.workbench.stageLayout
        } set: { mode in
            deps.workbench.section = .sessions
            deps.workbench.setStageLayout(mode)
        }
    }

    var body: some View {
        SegmentedPill(selection: layout, options: [
            SegmentOption(value: .single, title: String(localized: "Single view"), symbol: .single),
            SegmentOption(value: .grid, title: String(localized: "Grid view"), symbol: .grid),
        ], symbolic: true, radius: Radius.md, segmentPadding: 10, identifier: "sidebar.layout")
    }
}

struct AccountCapsule: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme

    var body: some View {
        if let prompt = deps.signInPrompt {
            let approving = deps.account.userId != nil
            Button { deps.beginSignIn() } label: {
                HStack(spacing: 9) {
                    Image(icon: approving ? .shieldCheck : .person.fill)
                        .font(.system(size: 9, weight: .bold))
                        .frame(width: 20, height: 20)
                        .overlay {
                            Circle().strokeBorder(style: StrokeStyle(lineWidth: 1, dash: approving ? [] : [2.4, 2]))
                                .opacity(approving ? 0 : 0.55)
                        }
                    Text(prompt)
                    Spacer(minLength: 0)
                    if approving {
                        StatusSign(form: .hand)
                    }
                }
                .padding(.horizontal, -6).frame(height: 34)
            }
            .buttonStyle(.kodosi(.secondary))
            .disabled(deps.account.signingIn)
            .accessibilityIdentifier("header.signIn")
        } else {
            Button { deps.workbench.showAccount() } label: {
                PersonAvatar(name: deps.account.selfName, size: 24, isSelf: true)
                    .overlay(alignment: .topTrailing) {
                        if !deps.account.deviceRequests.isEmpty || deps.account.otherDeviceReset != nil {
                            StatusSign(form: .hand, size: 9, backing: theme.colors.ground).offset(x: 5, y: -5)
                                .transition(AnyTransition.pop)
                        }
                    }
                    .animation(theme.motion.snappy, value: deps.account.deviceRequests.isEmpty && deps.account.otherDeviceReset == nil)
                    .frame(width: 34, height: 34)
                    .hoverRow()
            }
            .buttonStyle(PressScaleStyle())
            .tip(verbatim: deps.account.selfName).accessibilityLabel(Text("Account"))
            .accessibilityIdentifier("sidebar.account")
        }
    }
}
