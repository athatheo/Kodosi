import KodosiBridge
import KodosiDesign
import SwiftUI

struct SidebarSessionRow: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    @AppStorage(SummaryFirst.storageKey) private var summaryFirst = false
    let session: RuntimeSession
    let selected: Bool
    let pill: Namespace.ID
    var showsOwner = true
    @State private var hovered = false
    @State private var closing = false
    @State private var renaming = false

    private var staged: Bool {
        deps.stage.staged.contains(session.id)
    }

    private var sharing: String? {
        if let label = session.projectSharingLabel { return label }
        return session.isOwner && !session.sharedWith.isEmpty ? String(localized: "Shared") : nil
    }

    var body: some View {
        let showingHoverActions = hovered && !renaming
        HStack(spacing: 4) {
            if renaming {
                label
            } else {
                Button { deps.opener.open(session.id) } label: { label }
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
        .animation(theme.motion.hover, value: hovered)
        .animation(theme.motion.snappy, value: session.sign)
        .animation(theme.motion.snappy, value: session.workingHelpers > 0)
        .help(session.isConnected && !session.isTroubled ? (staged ? "" : String(localized: "Minimized")) : session.statusLabel)
        .contextMenu { menu }
        .sessionDrag(session, fromSidebar: true)
        .asksToClose(session, $closing, canvas: deps.canvas) { Task { await deps.close(session) } }
        // The list scrolls to a row by this. The identity that its loop gives it is not enough.
        .id(session.id)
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
                    SessionNameField(session: session, renaming: $renaming, done: deps.stage.returnKeys).appTextStyle(.body)
                        .accessibilityIdentifier("\(AccessibilityIdentifier.sidebarSession(session.id)).name")
                } else {
                    Text(session.leadingSummary(summaryFirst) ?? session.name).appTextStyle(.body).fontWeight(selected ? .medium : .regular)
                        .foregroundStyle(staged || selected ? theme.colors.ink : theme.colors.inkMuted).lineLimit(1)
                        .contentTransition(.interpolate)
                }
                let active = session.activity != nil || session.progress != nil
                SessionLine(session) {
                    if session.place != nil || active {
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
                        .foregroundStyle(theme.colors.inkFaint)
                    }
                }
                .appTextStyle(.caption).fontWeight(.regular)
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
                    deps.stage.dismiss(session.id)
                }
            }
            IconButton(title: "Close session", symbol: .close,
                       identifier: "\(AccessibilityIdentifier.sidebarSession(session.id)).close", size: 22, destructive: true)
            {
                closing = true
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
            if let sign = session.sign {
                StatusSign(form: sign).transition(AnyTransition.pop)
            } else if session.isTroubled {
                CautionDot()
            }
            if showsOwner, !session.isOwner, let owner = session.ownerName {
                PersonAvatar(name: owner, key: session.ownerUserId, size: 15).help(String(localized: "Shared by \(owner)"))
            }
        }
        .padding(.trailing, 6)
    }

    @ContentBuilder
    private var menu: some View {
        Button("Open") { deps.opener.open(session.id) }
        if staged {
            Button("Minimize") { deps.stage.dismiss(session.id) }
        }
        Divider()
        Button(deps.stage.isPinned(session.id) ? "Unpin" : "Pin") {
            withAnimation(theme.motion.spring) { deps.stage.togglePin(session.id) }
        }
        Button(session.unseen ? "Mark as read" : "Mark as unread") { deps.sessions.markUnread(session, !session.unseen) }
        if session.isOwner {
            Button("Rename…") { renaming = true }
        }
        Divider()
        if session.canControl, session.canOpen {
            Button("Open Browser") {
                guard deps.opener.open(session.id) else { return }
                deps.stage.openCanvas(session.id, at: .browser)
                deps.openBrowser(of: session)
            }
            Button("Add a File…") {
                if deps.opener.open(session.id), deps.addFile(to: session) {
                    deps.stage.openCanvas(session.id, at: .files)
                }
            }
        }
        if session.isOwner {
            Button("Share…") {
                if deps.opener.open(session.id) {
                    deps.workbench.overlay = .share(session.id)
                }
            }
        }
        Button("Details") { deps.workbench.overlay = .details(session.id) }
        Divider()
        Button("Close session", role: .destructive) { closing = true }.disabled(!session.canClose)
    }
}
