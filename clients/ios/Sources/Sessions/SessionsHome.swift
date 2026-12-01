import KodosiBridge
import KodosiDesign
import SwiftUI

struct SessionsHome: View {
    @Environment(AppModel.self) private var model
    @Environment(\.theme) private var theme
    @Environment(\.openRoute) private var openRoute
    @State private var query = ""
    @State private var prompt: SessionPrompt?
    @State private var newSession: NewSessionRequest?

    private var store: SessionStore {
        model.sessions
    }

    var body: some View {
        let sessions = SessionCatalog.matching(store.entries.filter { !$0.hidden }, query: query)
        let computers = SessionComputerGroup.groups(sessions)
        let online = model.account.computers.map(\.deviceId)
        let placeholder = Placeholder(isEmpty: sessions.isEmpty, listed: store.loaded && store.listed, searching: !query.isEmpty)
        List {
            ForEach(computers) { computer in
                let power = computer.computerId.flatMap { model.power.computers[$0] }
                ComputerHeader(group: computer, newSession: starting(SessionCatalog.newSession(on: computer, online: online)),
                               power: power, open: power.map { power in { openRoute(ComputerRoute(deviceId: power.deviceId)) } })
                {
                    if let id = computer.computerId {
                        model.power.wake(id)
                    }
                }
                .cardRow(top: computer.id == computers.first?.id ? 4 : 18, bottom: 0)
                ForEach(computer.folders) { folder in
                    if folder.directory != nil {
                        FolderHeader(folder: folder, newSession: starting(SessionCatalog.newSession(in: folder, online: online)))
                            .cardRow(top: folder.id == computer.folders.first?.id ? 0 : 6, bottom: 0, indent: Self.folderIndent)
                    }
                    ForEach(folder.sessions) { session in
                        row(session, indent: folder.directory == nil ? 0 : Self.folderIndent)
                    }
                }
            }
        }
        .listStyle(.plain)
        .environment(\.defaultMinListRowHeight, 0)
        .scrollContentBackground(.hidden)
        .background(theme.colors.surface)
        .readableWidth()
        .overlay { emptyContent(placeholder) }
        .animation(theme.motion.fade, value: placeholder)
        .animation(theme.motion.soft, value: computers.flatMap { $0.folders.map(\.id) })
        .tabPage("Sessions")
        .toolbar {
            ToolbarItem(placement: .primaryAction) {
                IconButton(title: "New session", symbol: .add, identifier: "terminals.new", size: 32) {
                    newSession = NewSessionRequest()
                }
            }
            .sharedBackgroundVisibility(.hidden)
        }
        .pageSearch($query, prompt: Text("Search sessions"))
        .refreshable { await store.refresh() }
        .navigationDestination(for: SessionRoute.self) { route in
            SessionScreen(sessionId: route.sessionId)
        }
        .navigationDestination(for: ComputerRoute.self) { route in
            ComputerDetailView(deviceId: route.deviceId)
        }
        .sessionPrompts($prompt)
        .newSessionSheet($newSession)
        .sensoryFeedback(.impact(weight: .medium), trigger: store.listed ? store.needsYou.map(\.id) : nil) { old, new in
            arrived(old, new)
        }
        .sensoryFeedback(.success, trigger: store.listed ? finished : nil) { old, new in
            arrived(old, new)
        }
        .accessibilityIdentifier("terminals.home")
    }

    private static let folderIndent: CGFloat = 8

    private func starting(_ request: NewSessionRequest?) -> (() -> Void)? {
        request.map { request in { newSession = request } }
    }

    private func arrived(_ old: [String]?, _ new: [String]?) -> Bool {
        guard let old, let new else { return false }
        return !Set(new).subtracting(old).isEmpty
    }

    private var finished: [String] {
        store.entries.filter { $0.waiting == .done && $0.attention }.map(\.id)
    }

    private func row(_ session: RuntimeSession, indent: CGFloat) -> some View {
        let identifier = "terminals.row.\(AccessibilityIdentifier.token(session.id))"
        return SessionListCard(
            session: session, sign: store.sign(of: session), viewers: model.viewers(of: session), showsOwner: false, showsFolder: false,
        ) {
            openRoute(SessionRoute(sessionId: session.id))
        }
        .cardRow(indent: indent)
        .swipeActions(edge: .leading) {
            if session.isOwner {
                Button("Rename", icon: .edit) { prompt = .rename(session) }
                    .tint(TileTint.graphite)
                    .accessibilityIdentifier("\(identifier).rename")
            }
        }
        .swipeActions(edge: .trailing, allowsFullSwipe: false) {
            if session.isOwner {
                Button("Close", icon: .close, role: .destructive) { prompt = .closing(session) }
                    .tint(theme.colors.danger)
                    .disabled(!session.canClose)
                    .accessibilityIdentifier("\(identifier).close")
            } else if session.canLeave {
                Button("Leave", icon: .leave, role: .destructive) { prompt = .leave(session) }
                    .tint(theme.colors.danger)
                    .accessibilityIdentifier("\(identifier).leave")
            }
        }
        .contextMenu { actions(for: session) }
        .accessibilityIdentifier(identifier)
    }

    @ContentBuilder
    private func actions(for session: RuntimeSession) -> some View {
        if session.unseen {
            Button("Mark as read", icon: .answered) { store.markUnread(session, false) }
        } else {
            Button("Mark as unread", icon: .appBadge) { store.markUnread(session, true) }
        }
        if session.isOwner {
            Button("Rename", icon: .edit) { prompt = .rename(session) }
        }
        if session.canControl {
            Button("Interrupt", icon: .stop.fill) { store.interrupt(session) }
        }
        if session.canLeave {
            Button("Leave", icon: .leave, role: .destructive) { prompt = .leave(session) }
        }
        if session.canClose {
            Button("Close session", icon: .close, role: .destructive) { prompt = .closing(session) }
        }
    }

    private enum Placeholder: Equatable {
        case loading, nothingMatches, noTerminals

        init?(isEmpty: Bool, listed: Bool, searching: Bool) {
            guard isEmpty else { return nil }
            self = !listed ? .loading : searching ? .nothingMatches : .noTerminals
        }
    }

    private func emptyContent(_ placeholder: Placeholder?) -> some View {
        ZStack {
            switch placeholder {
            case .loading:
                SessionsLoading()
                    .transition(.opacity)
            case .nothingMatches:
                NothingMatches()
                    .transition(.opacity)
            case .noTerminals:
                SessionsEmpty()
                    .transition(.opacity)
            case nil:
                EmptyView()
            }
        }
    }
}

private struct ComputerHeader: View {
    @Environment(\.theme) private var theme
    let group: SessionComputerGroup
    let newSession: (() -> Void)?
    let power: ComputerPower?
    let open: (() -> Void)?
    let wake: () -> Void

    var body: some View {
        HStack(spacing: 7) {
            Group {
                if let open {
                    Button(action: open) { caption.contentShape(Rectangle()) }
                        .buttonStyle(PressScaleStyle(scale: 0.97))
                } else {
                    caption
                }
            }
            .accessibilityElement(children: .combine)
            .accessibilityAddTraits(.isHeader)
            .accessibilityIdentifier("terminals.computer.\(AccessibilityIdentifier.token(group.id))")
            Spacer(minLength: 0)
            if power?.busy == .waking {
                Text("Waking…").appTextStyle(.caption)
                    .accessibilityIdentifier("terminals.group.waking.\(AccessibilityIdentifier.token(group.id))")
            } else if power?.canWake == true {
                Button("Wake", action: wake)
                    .buttonStyle(.kodosi(.ghost, size: .small))
                    .accessibilityLabel(Text("Wake \(group.title)"))
                    .accessibilityIdentifier("terminals.group.wake.\(AccessibilityIdentifier.token(group.id))")
            }
            if let newSession {
                IconButton(
                    title: "New session", symbol: .add, identifier: "terminals.group.new.\(AccessibilityIdentifier.token(group.id))", size: 28,
                    action: newSession,
                )
                .accessibilityValue(Text(verbatim: group.title))
            }
        }
        .foregroundStyle(theme.colors.inkMuted)
        .frame(minHeight: 44)
    }

    private var caption: some View {
        HStack(spacing: 7) {
            ComputerCaption(title: group.title, system: model.power.system(of: group.computerId), ownerName: group.owner?.name, ownerKey: group.owner?.userId, away: group.away, size: 18,
                            style: .subhead)
            Text(group.sessions.count, format: .number)
                .appTextStyle(.caption)
                .monospacedDigit()
                .foregroundStyle(theme.colors.inkFaint)
                .fixedSize()
            if open != nil {
                Image(icon: .chevronRight)
                    .font(scaled: 10, weight: .semibold)
                    .foregroundStyle(theme.colors.inkFaint)
            }
        }
    }
}

private struct FolderHeader: View {
    @Environment(\.theme) private var theme
    let folder: SessionFolderGroup
    let newSession: (() -> Void)?

    var body: some View {
        HStack(spacing: 6) {
            Image(icon: .folder.fill)
                .font(.footnote.weight(.semibold))
                .foregroundStyle(theme.colors.inkFaint)
            Text(folder.name)
                .appTextStyle(.footnote)
                .fontWeight(.medium)
                .foregroundStyle(theme.colors.inkMuted)
                .lineLimit(1)
            Spacer(minLength: 0)
        }
        .frame(minHeight: 30)
        .contentShape(Rectangle())
        .contextMenu {
            if let newSession {
                Button("New session here", icon: .add, action: newSession)
            }
        }
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.isHeader)
        .accessibilityActions {
            if let newSession {
                Button("New session here", action: newSession)
            }
        }
        .accessibilityIdentifier("terminals.folder.\(AccessibilityIdentifier.token(folder.id))")
    }
}

struct NothingMatches: View {
    @Environment(\.theme) private var theme

    var body: some View {
        Text("Nothing matches.")
            .appTextStyle(.footnote)
            .foregroundStyle(theme.colors.inkMuted)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
            .padding(.top, 40)
    }
}

extension View {
    func cardRow(top: CGFloat = 5, bottom: CGFloat = 5, indent: CGFloat = 0) -> some View {
        listRowInsets(EdgeInsets(top: top, leading: 16 + indent, bottom: bottom, trailing: 16))
            .listRowSeparator(.hidden)
            .listRowBackground(Color.clear)
    }
}
