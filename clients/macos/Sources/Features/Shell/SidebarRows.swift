import KodosiBridge
import KodosiDesign
import SwiftUI

enum SidebarIndent {
    static let header: CGFloat = 8
}

struct SidebarNavRow: View {
    @Environment(\.theme) private var theme
    let title: LocalizedStringKey
    let symbol: KodosiIcon
    let identifier: String
    let badge: Int
    let selected: Bool
    let pill: Namespace.ID
    var tint: Color?
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack(spacing: 10) {
                Image(icon: symbol).font(scaled: 13, weight: .medium)
                    .foregroundStyle(tint ?? (selected ? theme.colors.accentStrong : theme.colors.inkMuted)).frame(width: 22)
                Text(title).appTextStyle(.body).fontWeight(selected ? .medium : .regular).foregroundStyle(theme.colors.ink)
                Spacer(minLength: 0)
                if badge > 0 {
                    CountBadge(count: badge).transition(AnyTransition.pop)
                }
            }
            .padding(.horizontal, 8).frame(height: 32)
            .background {
                if selected {
                    SelectionPill(namespace: pill)
                }
            }
            .hoverRow(selected: selected)
        }
        .buttonStyle(.plain)
        .accessibilityIdentifier(identifier)
        .accessibilityAddTraits(selected ? .isSelected : [])
    }
}

struct SidebarProjectRow: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    let project: ProjectEntry
    let selected: Bool
    let pill: Namespace.ID
    @State private var dropping = false

    private var live: [RuntimeSession] {
        deps.projectSessions(project.id)
    }

    var body: some View {
        Button { deps.openProject(project) } label: {
            HStack(spacing: 9) {
                ProjectSigil(key: project.id, size: 22).fold(.project(project.id), at: .row)
                Text(project.name).appTextStyle(.body).fontWeight(selected || project.unread ? .medium : .regular)
                    .foregroundStyle(theme.colors.ink).lineLimit(1)
                Spacer(minLength: 4)
                if project.unread {
                    NewDot().padding(.trailing, 4).transition(AnyTransition.pop)
                } else if live.contains(where: \.needsUser) {
                    StatusSign(form: .hand).transition(AnyTransition.pop)
                } else if live.contains(where: \.working) {
                    BreathingDot(color: theme.colors.glowOrange, size: 6).padding(.trailing, 4)
                }
            }
            .padding(.horizontal, 8).frame(height: 34)
            .background {
                if selected {
                    SelectionPill(namespace: pill)
                }
            }
            .hoverRow(selected: selected)
            .overlay { DropSlot(radius: Radius.md, shown: dropping) }
        }
        .buttonStyle(.plain)
        .contextMenu {
            Button(project.unread ? "Mark as read" : "Mark as unread") { deps.projects.markUnread(project.id, !project.unread) }
        }
        .projectDrop(project.id, deps: deps, targeted: $dropping)
        .animation(theme.motion.snappy, value: dropping)
        .accessibilityIdentifier("projects.project.\(AccessibilityIdentifier.token(project.id))")
        .accessibilityAddTraits(selected ? .isSelected : [])
        .accessibilityValue(project.unread ? Text("New messages") : Text(verbatim: ""))
        .animation(theme.motion.snappy, value: project.unread)
    }
}

struct SidebarInvitationRow: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    let invitation: ProjectInvitationEntry

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 9) {
                ProjectSigil(key: invitation.projectId, size: 22)
                VStack(alignment: .leading, spacing: 1) {
                    Text(invitation.projectName).appTextStyle(.body).fontWeight(.medium).foregroundStyle(theme.colors.ink).lineLimit(1)
                    Text("\(invitation.inviterName) invited you").appTextStyle(.caption).foregroundStyle(theme.colors.inkMuted).lineLimit(1)
                }
            }
            HStack(spacing: 6) {
                Button("Join") { deps.respond(to: invitation, accept: true) }
                    .buttonStyle(.kodosi(.primary, size: .small))
                    .accessibilityIdentifier("projects.invitation.\(AccessibilityIdentifier.token(invitation.id)).join")
                Button("Not now") { deps.respond(to: invitation, accept: false) }
                    .buttonStyle(.kodosi(.ghost, size: .small))
            }
        }
        .padding(10)
        .frame(maxWidth: .infinity, alignment: .leading)
        .raised(Radius.lg, fill: theme.colors.raised)
        .padding(.vertical, 2)
    }
}

private struct SidebarHeaderActions<Content: View>: View {
    @ContentBuilder let content: () -> Content

    var body: some View {
        HStack(spacing: 2, content: content)
            .padding(.leading, 14)
            .background {
                LinearGradient(
                    stops: [.init(color: .clear, location: 0), .init(color: .black, location: 0.28)],
                    startPoint: .leading, endPoint: .trailing,
                )
                .blendMode(.destinationOut)
                .allowsHitTesting(false)
            }
            .transition(.opacity)
    }
}

struct SidebarFolderHeader: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    @State private var hovered = false
    @State private var branching = false
    @State private var choosingOffline = false
    let group: SessionFolderGroup
    let collapsed: Bool
    var underCaption = false
    let toggle: () -> Void

    private var branches: Bool {
        group.computer == nil && group.sessions.contains { $0.repository == true }
    }

    private var newTitle: LocalizedStringKey {
        group.newestAgentTerminal.map { "New \($0.agent.label) here" } ?? "New session here"
    }

    var body: some View {
        let showingActions = (group.away && (hovered || choosingOffline))
            || (group.canStartTerminal && group.directory != nil && (hovered || branching))
        Button(action: toggle) {
            HStack(spacing: 6) {
                Image(icon: .folder.fill)
                    .font(scaled: 10, weight: .medium).foregroundStyle(theme.colors.inkFaint).frame(width: 13)
                Text(group.name)
                    .appTextStyle(.caption).foregroundStyle(hovered ? theme.colors.inkMuted : theme.colors.inkFaint)
                    .lineLimit(1).layoutPriority(1)
                FoldTriangle(collapsed: collapsed)
                Spacer(minLength: 4)
                if collapsed {
                    SessionFoldMarks(sessions: group.sessions)
                        .opacity(showingActions ? 0 : 1)
                }
            }
            .padding(.leading, SidebarIndent.header).padding(.trailing, 4).frame(height: 24).contentShape(Rectangle())
        }
        .buttonStyle(.plain).help(group.directory ?? group.name)
        .accessibilityValue(Text(collapsed ? "Collapsed" : "Expanded"))
        .accessibilityIdentifier("sidebar.folder.\(AccessibilityIdentifier.token(group.id))")
        .contextMenu {
            if group.canStartTerminal, let directory = group.directory {
                if let like = group.newestAgentTerminal {
                    Button(newTitle) { deps.openSession(in: directory, computer: group.computerId, like: like.id) }
                }
                Button("New session here") { deps.openSession(in: directory, computer: group.computerId) }
                if branches {
                    Button("New session on a new branch…") { branching = true }
                }
            }
            if group.away {
                if group.canStartTerminal, group.directory != nil {
                    Divider()
                }
                Button("Close sessions", role: .destructive) { choosingOffline = true }
            }
        }
        .overlay(alignment: .trailing) {
            if showingActions {
                SidebarHeaderActions {
                    if group.away, hovered || choosingOffline {
                        IconButton(title: "Close sessions", symbol: .close,
                                   identifier: "sidebar.folder.\(AccessibilityIdentifier.token(group.id)).close", size: 20, destructive: true)
                        {
                            choosingOffline = true
                        }
                    }
                    if group.canStartTerminal, let directory = group.directory {
                        if branches, hovered || branching {
                            IconButton(title: "New session on a new branch", symbol: .branch,
                                       identifier: "sidebar.folder.\(AccessibilityIdentifier.token(group.id)).branch", size: 20, open: branching)
                            {
                                branching = true
                            }
                            .kodosiPopover(isPresented: $branching, arrowEdge: .trailing) { NewBranchPopover(directory: directory) }
                        }
                        if hovered {
                            IconButton(title: newTitle, symbol: .add,
                                       identifier: "sidebar.folder.\(AccessibilityIdentifier.token(group.id)).new", size: 20)
                            {
                                deps.openSession(in: directory, computer: group.computerId, like: group.newestAgentTerminal?.id)
                            }
                        }
                    }
                }
            }
        }
        .compositingGroup()
        .padding(.top, underCaption ? 1 : 8)
        .contentShape(Rectangle())
        .onHover { hovered = $0 }
        .animation(theme.motion.hover, value: hovered)
        .offlineChoice($choosingOffline, for: group.sessions)
    }
}

struct SidebarPinnedHeader: View {
    @Environment(\.theme) private var theme

    var body: some View {
        HStack(spacing: 6) {
            Image(icon: .pin.fill).font(scaled: 9, weight: .semibold)
                .foregroundStyle(theme.colors.inkFaint).frame(width: 13)
            Text("Pinned").appTextStyle(.caption).foregroundStyle(theme.colors.inkFaint)
            Spacer(minLength: 0)
        }
        .padding(.leading, SidebarIndent.header).frame(height: 24).padding(.top, 6)
        .accessibilityElement(children: .combine).accessibilityAddTraits(.isHeader)
        .accessibilityIdentifier("sidebar.pinned")
    }
}

struct SidebarComputerHeader: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    @State private var hovered = false
    @FocusState private var focused: Bool
    let group: SessionComputerGroup
    let collapsed: Bool
    var first = false
    let toggle: () -> Void

    private var machine: Machine? {
        guard group.owner == nil else { return nil }
        return deps.machines.first { group.computer == nil ? $0.own : $0.id == group.computerId }
    }

    var body: some View {
        let target = hovered || focused ? machine : nil
        let identifier = "sidebar.computer.\(AccessibilityIdentifier.token(group.id))"
        Button(action: toggle) {
            HStack(spacing: 6) {
                ComputerCaption(title: group.title, system: deps.hostSystem(group.computerId), ownerName: group.owner?.name, ownerKey: group.owner?.userId, away: group.away,
                                size: 14, style: .footnote)
                    .truncationMode(.middle)
                    .fontWeight(.semibold)
                FoldTriangle(collapsed: collapsed)
                Spacer(minLength: 4)
                if collapsed {
                    SessionFoldMarks(sessions: group.sessions)
                        .opacity(target == nil ? 1 : 0)
                }
            }
            .foregroundStyle(hovered ? theme.colors.ink : theme.colors.inkMuted)
            .padding(.leading, SidebarIndent.header).padding(.trailing, 4).frame(height: 26).contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .help(help)
        .accessibilityLabel(Text(help)).accessibilityAddTraits(.isHeader)
        .accessibilityValue(Text(collapsed ? "Collapsed" : "Expanded"))
        .accessibilityIdentifier(identifier)
        .contextMenu {
            if let machine {
                Button("Machine settings") { deps.workbench.showMachines(machine.id) }
            }
        }
        .overlay(alignment: .trailing) {
            if let target {
                SidebarHeaderActions {
                    if target.asleep, target.power?.canWake == true {
                        IconButton(title: "Wake", symbol: .alarm, identifier: "\(identifier).wake", size: 20) {
                            deps.power.wake(target.id)
                        }
                    }
                    IconButton(title: "Machine settings", symbol: .settings, identifier: "\(identifier).settings", size: 20) {
                        deps.workbench.showMachines(target.id)
                    }
                }
            }
        }
        .compositingGroup()
        .contentShape(Rectangle())
        .focused($focused)
        .onHover { hovered = $0 }
        .animation(theme.motion.hover, value: hovered)
        .padding(.top, first ? 0 : 16)
    }

    private var help: String {
        guard let computer = group.computer else { return group.title }
        let place = group.owner.map { String(localized: "\($0.name)'s \(computer)") } ?? computer
        return group.away ? String(localized: "\(place) is offline") : place
    }
}

struct SidebarSessionRow: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    @AppStorage(SummaryFirst.storageKey) private var summaryFirst = false
    let session: RuntimeSession
    let selected: Bool
    let pill: Namespace.ID
    var showsOwner = true
    @State private var hovered = false
    @State private var confirmingClose = false
    @State private var choosingOffline = false
    @State private var renaming = false
    @State private var draft = ""
    @FocusState private var nameFocused: Bool

    private var staged: Bool {
        deps.workbench.stagedSessionIds.contains(session.id)
    }

    private var troubled: Bool {
        session.isTroubled
    }

    private var sharing: String? {
        if session.projectId != nil {
            return session.projectName.map { String(localized: "Shared with project \($0)") } ?? String(localized: "Shared with a project")
        }
        return session.isOwner && !session.sharedWith.isEmpty ? String(localized: "Shared") : nil
    }

    var body: some View {
        let showingHoverActions = hovered && !renaming
        HStack(spacing: 4) {
            if renaming {
                label
            } else {
                Button { deps.activateSession(session.id) } label: { label }
                    .buttonStyle(.plain)
                    .accessibilityIdentifier(AccessibilityIdentifier.sidebarSession(session.id))
                    .accessibilityAddTraits(selected ? .isSelected : [])
                    .accessibilityValue(Text(sharing ?? ""))
            }
            statusMarks
                .opacity(showingHoverActions ? 0 : 1)
        }
        .padding(.leading, SidebarIndent.header).padding(.trailing, 4).frame(height: 38)
        .overlay(alignment: .trailing) {
            if showingHoverActions {
                let rowFill = selected ? theme.colors.raised : theme.colors.ground.mix(with: theme.colors.ink, by: 0.06)
                hoverActions
                    .padding(.trailing, 4)
                    .padding(.leading, 18)
                    .frame(maxHeight: .infinity)
                    .background(
                        LinearGradient(
                            stops: [
                                .init(color: rowFill.opacity(0), location: 0),
                                .init(color: rowFill, location: 0.3),
                            ],
                            startPoint: .leading, endPoint: .trailing,
                        ),
                    )
                    .clipShape(RoundedRectangle(cornerRadius: Radius.md, style: .continuous))
                    .transition(.opacity)
            }
        }
        .background {
            if selected {
                SelectionPill(namespace: pill)
            }
        }
        .hoverRow(selected: selected)
        .onHover { hovered = $0 }
        .task(id: renaming) {
            if renaming {
                nameFocused = true
            }
        }
        .animation(theme.motion.hover, value: hovered)
        .animation(theme.motion.snappy, value: deps.sign(of: session))
        .animation(theme.motion.snappy, value: session.workingHelpers > 0)
        .help(session.isConnected && !troubled ? (staged ? "" : String(localized: "Minimized")) : session.statusLabel(online: deps.account.online))
        .contextMenu { menu }
        .sessionDrag(session, fromSidebar: true)
        .confirmationDialog("Close \(session.name)?", isPresented: $confirmingClose, titleVisibility: .visible) {
            Button("Close", role: .destructive) { Task { await deps.close(session) } }
            Button("Cancel", role: .cancel) {}
        } message: { Text("Its programs stop.") }
        .offlineChoice($choosingOffline, for: [session])
    }

    private func askToClose() {
        if session.hostOffline {
            choosingOffline = true
        } else {
            confirmingClose = true
        }
    }

    private var label: some View {
        HStack(spacing: 9) {
            AgentMark(session: session, size: 22, activity: deps.activity(of: session))
                .overlay(alignment: .bottomTrailing) {
                    if let sharing {
                        ShareBadge(project: session.projectId, ring: selected ? theme.colors.raised : theme.colors.ground)
                            .offset(x: 4, y: 4)
                            .help(sharing)
                    }
                }
                .fold(.session(session.id), at: .row)
            VStack(alignment: .leading, spacing: 1) {
                if renaming {
                    TextField("Name", text: $draft)
                        .textFieldStyle(.plain).appTextStyle(.body).focused($nameFocused)
                        .onSubmit { deps.rename(session, to: draft); renaming = false }
                        .onExitCommand { renaming = false }
                        .onChange(of: nameFocused) { _, focused in
                            if !focused {
                                renaming = false
                            }
                        }
                        .accessibilityIdentifier("\(AccessibilityIdentifier.sidebarSession(session.id)).name")
                } else {
                    Text(session.leadingSummary(summaryFirst) ?? session.name).appTextStyle(.body).fontWeight(selected ? .medium : .regular)
                        .foregroundStyle(staged || selected ? theme.colors.ink : theme.colors.inkMuted).lineLimit(1)
                        .contentTransition(.interpolate)
                }
                let active = session.activity != nil || session.progress != nil
                if session.status == .offline {
                    Text(session.statusLabel(online: deps.account.online)).appTextStyle(.caption).fontWeight(.regular).foregroundStyle(theme.colors.inkFaint)
                        .lineLimit(1)
                } else if session.place != nil || active {
                    HStack(spacing: 4) {
                        if let place = session.place {
                            SessionPlace(place: place, glyphFont: .system(size: theme.scaled(9), weight: .semibold)).layoutPriority(1)
                                .help(session.placeLabel ?? "")
                        }
                        if active {
                            if session.place != nil {
                                Text(verbatim: "·")
                            }
                            SessionActivityText(session: session, naming: session.leadingSummary(summaryFirst) != nil)
                        }
                    }
                    .appTextStyle(.caption).fontWeight(.regular).foregroundStyle(theme.colors.inkFaint)
                }
            }
            Spacer(minLength: 0)
        }
        .contentShape(Rectangle())
    }

    private var hoverActions: some View {
        HStack(spacing: 0) {
            if staged {
                IconButton(title: "Minimize", symbol: .minimize,
                           identifier: "\(AccessibilityIdentifier.sidebarSession(session.id)).minimize", size: 22)
                {
                    deps.dismissSession(session.id)
                }
            }
            IconButton(title: "Close session", symbol: .close,
                       identifier: "\(AccessibilityIdentifier.sidebarSession(session.id)).close", size: 22, destructive: true)
            {
                askToClose()
            }.disabled(!session.canClose)
        }
    }

    private var statusMarks: some View {
        HStack(spacing: 5) {
            let viewers = deps.viewers(of: session)
            if !viewers.isEmpty {
                AvatarStack(people: viewers, size: 15, limit: 2, ring: selected ? theme.colors.raised : theme.colors.ground)
            }
            if session.workingHelpers > 0 {
                HelperMarks(session: session).transition(AnyTransition.pop)
            }
            if let sign = deps.sign(of: session) {
                StatusSign(form: sign).transition(AnyTransition.pop)
            } else if troubled {
                Circle().fill(theme.colors.caution).frame(width: 6, height: 6)
            }
            if showsOwner, !session.isOwner, let owner = session.ownerName {
                PersonAvatar(name: owner, key: session.ownerUserId, size: 15).help(String(localized: "Shared by \(owner)"))
            }
        }
        .padding(.trailing, 6)
    }

    @ContentBuilder
    private var menu: some View {
        Button("Open") { deps.activateSession(session.id) }
        if staged {
            Button("Minimize") { deps.dismissSession(session.id) }
        }
        Divider()
        Button(deps.workbench.isPinned(session.id) ? "Unpin" : "Pin") {
            withAnimation(theme.motion.spring) { deps.workbench.togglePin(session.id) }
        }
        Button(session.unseen ? "Mark as read" : "Mark as unread") { deps.markUnread(session, !session.unseen) }
        if session.isOwner {
            Button("Rename…") { draft = session.name; renaming = true }
        }
        Divider()
        if session.canControl, session.canOpen {
            Button("Open Browser") {
                guard deps.activateSession(session.id) else { return }
                deps.workbench.openCanvas(session.id, at: .browser)
                deps.openBrowser(of: session)
            }
            Button("Add a File…") {
                if deps.activateSession(session.id), deps.addFile(to: session) {
                    deps.workbench.openCanvas(session.id, at: .files)
                }
            }
        }
        if session.isOwner {
            Button("Share…") {
                if deps.activateSession(session.id) {
                    deps.workbench.sharingSessionId = session.id
                }
            }
        }
        Button("Details") { deps.workbench.detailsSessionId = session.id }
        Divider()
        Button("Close session", role: .destructive) { askToClose() }.disabled(!session.canClose)
    }
}
