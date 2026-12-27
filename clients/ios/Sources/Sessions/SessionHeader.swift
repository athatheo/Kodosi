import KodosiBridge
import KodosiDesign
import SwiftUI

/// The bar over a session: its name, its chat or its terminal, who is here, its canvas and its actions.
struct SessionBar: ToolbarContent {
    @Bindable var controller: SessionController
    let session: RuntimeSession
    let system: ComputerPower.System?
    let viewers: [AvatarStack.Person]
    let canvas: CanvasStore
    let wide: Bool
    /// Where the keys begin.
    @State private var keys: CGFloat = 0

    /// The room between the way back and the keys. The bar leaves out a title that asks for more.
    private var room: CGFloat {
        wide ? .infinity : max(60, keys - 88)
    }

    private var hasCanvas: Bool {
        session.canvas?.sections.isEmpty == false
    }

    private var twoFaces: Bool {
        session.face != nil || controller.chatting
    }

    var body: some ToolbarContent {
        ToolbarItem(placement: .principal) {
            AtMost(width: room) {
                // An iPhone has room for one key beside the two faces, and the canvas shows the changes too. The
                // visitors stand below the name there, so it keeps its room, and no key moves when somebody comes.
                SessionTitle(session: session, system: system, sign: session.sign, here: wide ? [] : viewers,
                             rename: session.isOwner ? { controller.prompt = .rename(session) } : nil,
                             changes: wide || !twoFaces || !hasCanvas ? session.changes : nil,
                             showChanges: controller.showChanges)
            }
        }
        .sharedBackgroundVisibility(.hidden)
        ToolbarItem(placement: .topBarTrailing) {
            HStack(spacing: 12) {
                if twoFaces {
                    SessionFaceSwitch(face: $controller.face, identifier: "terminal.face")
                }
                if wide {
                    Visitors(here: viewers, size: 22)
                }
                if hasCanvas {
                    CanvasKey(session: session, canvas: canvas, identifier: "terminal.canvas") { controller.openCanvas() }
                }
                SessionMenu(controller: controller, session: session)
            }
            .onGeometryChange(for: CGFloat.self) { $0.frame(in: .global).minX } action: { keys = $0 }
        }
        .sharedBackgroundVisibility(.hidden)
    }
}

/// Gives a view its own width, but never more than this one.
private struct AtMost: Layout {
    let width: CGFloat

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache _: inout ()) -> CGSize {
        let width = min(proposal.width ?? .infinity, width)
        return subviews.first?.sizeThatFits(ProposedViewSize(width: width, height: proposal.height)) ?? .zero
    }

    func placeSubviews(in bounds: CGRect, proposal _: ProposedViewSize, subviews: Subviews, cache _: inout ()) {
        subviews.first?.place(at: bounds.origin, proposal: ProposedViewSize(bounds.size))
    }
}

/// Who else has the session open.
private struct Visitors: View {
    let here: [AvatarStack.Person]
    let size: CGFloat

    var body: some View {
        if !here.isEmpty {
            AvatarStack(people: here, size: size, limit: 3)
                .accessibilityElement(children: .combine)
                .accessibilityLabel(Text("Here now: \(here.map(\.name).joined(separator: ", "))"))
        }
    }
}

struct SessionTitle: View {
    @Environment(\.theme) private var theme
    let session: RuntimeSession
    let system: ComputerPower.System?
    let sign: StatusSign.Form?
    let here: [AvatarStack.Person]
    let rename: (() -> Void)?
    let changes: BranchChanges?
    let showChanges: () -> Void

    var body: some View {
        HStack(spacing: 10) {
            title
            if let changes {
                BranchChangesKey(changes: changes, show: showChanges)
                    .accessibilityIdentifier("terminal.header.changes")
            }
        }
    }

    @ContentBuilder
    private var title: some View {
        if let rename {
            Button(action: rename) { label.frame(minHeight: 44).contentShape(Rectangle()) }
                .buttonStyle(PressScaleStyle(scale: 0.97))
                .accessibilityHint(Text("Renames the session"))
                .accessibilityIdentifier("terminal.header")
        } else {
            label
                .accessibilityElement(children: .combine)
                .accessibilityIdentifier("terminal.header")
        }
    }

    private var label: some View {
        HStack(spacing: 9) {
            AgentMark(session: session, size: 22, activity: session.mark(rested: .awake))
            VStack(alignment: .leading, spacing: 0) {
                HStack(spacing: 5) {
                    if rename != nil {
                        GhostKeyFace { name }
                    } else {
                        name
                    }
                    if session.workingHelpers > 0 {
                        HelperMarks(session: session).transition(AnyTransition.pop)
                    }
                    if let sign {
                        StatusSign(form: sign).transition(AnyTransition.pop)
                    }
                }
                HStack(spacing: 6) {
                    Visitors(here: here, size: 15)
                    ZStack(alignment: .leading) {
                        caption(of: captionKind)
                            .id(captionKind)
                            .transition(.opacity)
                    }
                    .appTextStyle(.caption)
                    .lineLimit(1)
                }
            }
        }
        .animation(theme.motion.soft, value: session.name)
        .animation(theme.motion.snappy, value: sign)
        .animation(theme.motion.snappy, value: session.workingHelpers > 0)
        .animation(theme.motion.fade, value: captionKind)
    }

    private var name: some View {
        Text(session.name)
            .appTextStyle(.subhead)
            .foregroundStyle(theme.colors.ink)
            .lineLimit(1)
            .contentTransition(.interpolate)
    }

    private enum Caption: Hashable {
        case notice(String), activity, place(String?)
    }

    private var captionKind: Caption {
        // The page below says how the connection is, with the key that tries again.
        if !session.unreachable, let notice = session.notice {
            .notice(notice)
        } else if session.activity != nil || session.progress != nil {
            .activity
        } else {
            .place(session.place?.name ?? session.folderName)
        }
    }

    @ContentBuilder
    private func caption(of kind: Caption) -> some View {
        switch kind {
        case let .notice(notice):
            Text(notice)
                .foregroundStyle(theme.colors.caution)
        case .activity:
            SessionActivityText(session: session)
                .foregroundStyle(theme.colors.inkMuted)
        case .place:
            let place = session.place
            let host = place == nil || session.kind == .remote ? session.hostLabel : nil
            let glyph = place.map { PlaceGlyph.symbol(for: $0.kind) } ?? .folder
            let whole = SessionLocation(host: host, system: system, glyph: glyph, name: place?.name ?? session.folderName)
            // What has no room as a whole is not there: first the folder goes, then the computer.
            ViewThatFits(in: .horizontal) {
                whole
                SessionLocation(host: host, system: system, glyph: glyph, name: nil)
                Color.clear.frame(width: 0, height: 0)
            }
            .accessibilityRepresentation { whole }
        }
    }
}

struct SessionMenu: View {
    @Environment(\.theme) private var theme
    @Bindable var controller: SessionController
    let session: RuntimeSession
    /// It is a key among those of the terminal.
    var capped = false

    var actions: SessionActions {
        SessionActions(controller: controller, session: session, finds: !capped)
    }

    var body: some View {
        Menu { actions } label: {
            if capped {
                Image(icon: .menu)
                    .font(.system(size: 14, weight: .semibold))
                    .foregroundStyle(theme.colors.accentStrong)
                    .modifier(TerminalCapFace(highlighted: false, fills: true))
            } else {
                ActionsKey().touchTarget()
            }
        }
        .menuStyle(.button)
        .buttonStyle(PressScaleStyle(scale: 0.9))
        .accessibilityLabel(Text("Session actions"))
        .accessibilityIdentifier("terminal.menu")
    }
}

struct SessionActions: View {
    @Environment(AppModel.self) private var model
    @Bindable var controller: SessionController
    let session: RuntimeSession
    let finds: Bool

    var body: some View {
        if finds, controller.showsChat, !session.showsChatProgress {
            Button("Find in chat", icon: .search) { controller.finding = true }
                .accessibilityIdentifier("terminal.menu.find")
        }
        if let changes = session.changes {
            Button(action: controller.showChanges) {
                Label(BranchChangesKey.title, icon: .diff)
                Text(verbatim: changes.short)
            }
            .accessibilityIdentifier("terminal.menu.changes")
        }
        if session.canControl {
            Section {
                Button("Open Browser", icon: .browserA) {
                    model.openBrowser(of: session)
                    controller.canvasOpen = true
                }
                .accessibilityIdentifier("terminal.menu.browser")
                if session.showsScreen == true {
                    Button("Open Screen", icon: CanvasSymbol.screen) {
                        model.openScreen(of: session)
                        controller.canvasOpen = true
                    }
                    .accessibilityIdentifier("terminal.menu.screen")
                }
                Button("Add a File…", icon: CanvasSymbol.addFile) { controller.addingFile = true }
                    .accessibilityIdentifier("terminal.menu.addFile")
            }
        }
        Section {
            if session.isOwner {
                Button("Rename", icon: .edit) { controller.prompt = .rename(session) }
                    .accessibilityIdentifier("terminal.menu.rename")
                Button("Share…", icon: .share) { controller.sharing = true }
                    .accessibilityIdentifier("terminal.menu.sharing")
            } else {
                Button("Sharing", icon: .shared) { controller.sharing = true }
                    .accessibilityIdentifier("terminal.menu.sharing")
            }
            if session.canControl {
                Button("Interrupt", icon: .stop.fill, action: controller.interrupt)
                    .accessibilityIdentifier("terminal.menu.interrupt")
            }
        }
        if session.canLeave || session.canClose { Divider() }
        SessionEndKeys(session: session, prompt: $controller.prompt)
    }
}
