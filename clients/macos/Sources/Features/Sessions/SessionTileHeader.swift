import KodosiBridge
import KodosiDesign
import SwiftUI

@MainActor
@Observable
final class TileHover {
    var inside = false
}

struct SessionTileHeader: View {
    static let height: CGFloat = 38

    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    @Environment(\.canvasPlace) private var canvasPlace
    let session: RuntimeSession
    let isFocused: Bool
    let projectEmbedded: Bool
    let inTitleBar: Bool
    let hover: TileHover
    let lit: Bool
    let viewers: [AvatarStack.Person]
    let fill: Color
    let isClosing: Bool
    @Binding var renaming: Bool
    var find: (() -> Void)?
    let select: () -> Void
    let close: () -> Void
    /// The name view starts again when renaming turns the drag off, so its draft lives here.
    @State private var draft = ""

    private var showsActions: Bool {
        hover.inside || lit
    }

    private var stageId: String {
        AccessibilityIdentifier.stageSession(session.id)
    }

    private var canvasOpen: Bool {
        canvasPlace.open == session.id
    }

    private var draggable: Bool {
        !projectEmbedded && !renaming
    }

    var body: some View {
        GeometryReader { room in
            header(compact: room.size.width < theme.scaled(520))
        }
        .frame(height: Self.height)
    }

    private func header(compact: Bool) -> some View {
        HStack(spacing: compact ? 6 : 9) {
            if projectEmbedded {
                SessionLocation(host: session.hostLabel, system: deps.hostSystem(session.hostDeviceId), glyph: .folder, name: session.folderName)
                    .help(session.workingDir ?? session.hostLabel)
                    .frame(maxHeight: .infinity)
                    .contentShape(Rectangle()).onTapGesture(perform: select)
                    .layoutPriority(1)
                if session.face != nil || face.wrappedValue == .chat {
                    SessionFaceSwitch(face: face, identifier: "\(stageId).face").transition(AnyTransition.pop)
                }
                if !compact, session.activity != nil || session.progress != nil {
                    HeaderActivity(session: session)
                        .frame(maxHeight: .infinity)
                        .contentShape(Rectangle()).onTapGesture(perform: select)
                }
            } else {
                HStack(spacing: 9) {
                    AgentMark(session: session, size: 20, activity: session.mark(rested: .awake))
                    SessionName(session: session, renaming: $renaming, draft: $draft, select: select, identifier: "\(stageId).name")
                }
                .sessionHeaderHandle(session, draggable: draggable, select: select)
                .layoutPriority(3)
                if session.face != nil || face.wrappedValue == .chat {
                    SessionFaceSwitch(face: face, identifier: "\(stageId).face").transition(AnyTransition.pop)
                }
                if !compact, session.activity != nil || session.progress != nil {
                    HeaderActivity(session: session)
                        .sessionHeaderHandle(session, draggable: draggable, select: select)
                }
                if !compact, session.workingHelpers > 0 {
                    HelperMarks(session: session)
                        .sessionHeaderHandle(session, draggable: draggable, select: select)
                        .transition(AnyTransition.pop)
                }
                if let sign = deps.sign(of: session) {
                    StatusSign(form: sign)
                        .sessionHeaderHandle(session, draggable: draggable, select: select)
                        .transition(AnyTransition.pop)
                }
                if !compact, let place = session.place {
                    SessionLocation(host: session.kind == .remote ? session.hostLabel : nil, system: deps.hostSystem(session.hostDeviceId), glyph: PlaceGlyph.symbol(for: place.kind), name: place.name)
                        .help(session.placeLabel ?? session.hostLabel)
                        .sessionHeaderHandle(session, draggable: draggable, select: select)
                        .layoutPriority(1)
                } else if !compact, session.kind == .remote {
                    SessionLocation(host: session.hostLabel, system: deps.hostSystem(session.hostDeviceId), glyph: .folder, name: nil)
                        .sessionHeaderHandle(session, draggable: draggable, select: select)
                        .layoutPriority(1)
                }
            }
            if !compact, let changes = session.changes {
                BranchChangesKey(changes: changes) { deps.showChanges(session) }
                    .accessibilityIdentifier("\(stageId).changes")
            }
            if inTitleBar {
                Color.clear.frame(minWidth: 4, maxWidth: .infinity).titleBarGap().layoutPriority(-1)
            } else {
                Color.clear.frame(minWidth: 4, maxWidth: .infinity)
                    .sessionHeaderHandle(session, draggable: draggable, select: select)
                    .layoutPriority(-1)
            }
            if deps.workbench.dosiOn, let (item, question) = deps.dosi.question(forTerminal: session) {
                DosiKeys(sessionId: session.id, item: item, question: question).layoutPriority(2).transition(AnyTransition.pop)
            }
            if session.offersContinue {
                Button("Continue") { deps.continueTask(session) }
                    .buttonStyle(.kodosi(.secondary, size: .small))
                    .accessibilityIdentifier("\(stageId).continue")
                    .transition(AnyTransition.pop)
            }
            status
            if !viewers.isEmpty {
                AvatarStack(people: viewers, size: 20, limit: compact ? 0 : 3, ring: fill)
                    .help(String(localized: "Here now: \(viewers.map(\.name).joined(separator: ", "))"))
            }
            if !canvasOpen {
                SessionTileTrailingControls(
                    session: session, isFocused: isFocused, projectEmbedded: projectEmbedded,
                    showsActions: showsActions, isClosing: isClosing, compact: compact, find: find, close: close,
                )
            }
        }
        .padding(.leading, 11).padding(.trailing, canvasOpen ? 10 + CanvasBody.clearance : 6)
    }

    private var face: Binding<SessionFace> {
        Binding {
            session.shownFace
        } set: { face in
            select()
            deps.pickFace(face, for: session.id)
        }
    }

    @ContentBuilder
    private var status: some View {
        if session.unreachable(online: deps.account.online), session.isConnected {
            Text("Offline").appTextStyle(.caption).foregroundStyle(theme.colors.caution).lineLimit(1)
                .accessibilityIdentifier("\(stageId).unreachable")
            Button("Try again") { deps.account.retryConnection() }
                .buttonStyle(.kodosi(.ghost, size: .small))
                .opacity(showsActions ? 1 : 0.28)
                .accessibilityIdentifier("\(stageId).unreachable.retry")
        } else {
            if session.kind == .remote, session.isConnected, session.status == .offline {
                let power = session.hostDeviceId.flatMap { deps.power.computers[$0] }
                Text(power?.problem ?? session.statusLabel).appTextStyle(.caption).foregroundStyle(theme.colors.caution).lineLimit(1)
                    .help(power?.problem ?? "")
                    .accessibilityIdentifier("\(stageId).offline")
                if power?.localNetworkRefused == true {
                    IconButton(title: "Open System Settings", symbol: .settings, identifier: "\(stageId).offline.localNetwork", size: 24) {
                        Privacy.open(.localNetwork)
                    }
                }
                if let power, power.away == .asleep {
                    Button(power.canWake ? "Wake" : "Waking…") { deps.power.wake(power.deviceId) }
                        .buttonStyle(.kodosi(.ghost, size: .small))
                        .disabled(!power.canWake)
                        .opacity(showsActions ? 1 : 0.28)
                        .accessibilityIdentifier("\(stageId).offline.wake")
                }
            }
            if session.kind == .remote, session.isConnected, let notice = session.message {
                Text(notice).appTextStyle(.caption).foregroundStyle(theme.colors.caution).lineLimit(1)
                    .accessibilityIdentifier("\(stageId).notice")
            }
        }
    }
}

struct SessionTileTrailingControls: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    @Environment(\.canvasPlace) private var canvasPlace
    let session: RuntimeSession
    let isFocused: Bool
    let projectEmbedded: Bool
    let showsActions: Bool
    let isClosing: Bool
    var compact = false
    var find: (() -> Void)?
    let close: () -> Void

    private var stageId: String {
        AccessibilityIdentifier.stageSession(session.id)
    }

    private var canvasOpen: Bool {
        canvasPlace.open == session.id
    }

    private var hasCanvas: Bool {
        !(session.canvas?.sections.isEmpty ?? true)
    }

    var body: some View {
        HStack(spacing: 6) {
            if let target = MeetingTarget(session) {
                MeetingKey(target: target)
                    .opacity(showsActions || (deps.listener.busy && deps.listener.target == target) ? 1 : 0.28)
            }
            if hasCanvas, !compact {
                CanvasDock(
                    session: session, store: deps.canvas,
                    chosen: canvasOpen ? deps.canvas.current(session)?.section : nil,
                    identifier: "\(stageId).canvas", compact: true,
                ) { section in
                    canvasPlace.show(session, section)
                }
                .transition(AnyTransition.pop)
            }
            IconButton(
                title: canvasOpen ? "Hide canvas" : "Canvas",
                symbol: canvasOpen ? .canvas.fill : .canvas,
                identifier: canvasOpen ? "canvas.hide" : "\(stageId).canvasToggle",
                size: 26, active: canvasOpen,
            ) {
                if canvasOpen {
                    canvasPlace.hide()
                } else {
                    canvasPlace.show(session, nil)
                }
            }
            Rectangle()
                .fill(theme.colors.hairline.opacity(0.8))
                .frame(width: 1, height: 14)
            HStack(spacing: 0) {
                SessionActions(session: session, stageId: stageId, isFocused: isFocused, projectEmbedded: projectEmbedded, find: find)
                IconButton(title: "Close session", symbol: .close, identifier: "\(stageId).close", size: 26, destructive: true, action: close)
                    .disabled(!session.canClose || isClosing)
            }
            .opacity(showsActions ? 1 : 0.28)
        }
        .animation(theme.motion.snappy, value: hasCanvas)
    }
}

private extension View {
    func sessionHeaderHandle(_ session: RuntimeSession, draggable: Bool, select: @escaping () -> Void) -> some View {
        frame(maxHeight: .infinity)
            .contentShape(Rectangle())
            .onTapGesture(perform: select)
            .sessionDrag(session, when: draggable)
    }
}

private struct HeaderActivity: View {
    @Environment(\.theme) private var theme
    let session: RuntimeSession

    var body: some View {
        ViewThatFits(in: .horizontal) {
            line
            line.frame(minWidth: theme.scaled(28), idealWidth: theme.scaled(28), maxWidth: .infinity, alignment: .leading)
            Color.clear.frame(width: 0, height: 0)
        }
        .help(session.activity ?? "")
    }

    private var line: some View {
        SessionActivityText(session: session).appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
    }
}

private struct SessionName: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    let session: RuntimeSession
    @Binding var renaming: Bool
    @Binding var draft: String
    let select: () -> Void
    let identifier: String
    @State private var hovered = false
    @FocusState private var focused: Bool

    var body: some View {
        if renaming {
            TextField("Name", text: $draft)
                .textFieldStyle(.plain).appTextStyle(.subhead).foregroundStyle(theme.colors.ink)
                .padding(.horizontal, 6).frame(minWidth: 120, maxWidth: 260).controlHeight(24)
                .background(theme.colors.well, in: RoundedRectangle(cornerRadius: Radius.xs, style: .continuous))
                .focused($focused)
                .task { focused = true }
                .onSubmit { deps.rename(session, to: draft); renaming = false }
                .onExitCommand { renaming = false }
                .onChange(of: focused) { _, now in
                    if !now {
                        renaming = false
                    }
                }
                .accessibilityIdentifier(identifier)
        } else if session.isOwner {
            Button {
                select()
                draft = session.name
                renaming = true
            } label: {
                GhostKeyFace(lit: hovered) { name }
            }
            .buttonStyle(.plain)
            .onHover { hovered = $0 }
            .animation(theme.motion.hover, value: hovered)
            .help(String(localized: "Rename"))
            .accessibilityHint(Text("Renames the session"))
            .accessibilityIdentifier(identifier)
        } else {
            name
        }
    }

    private var name: some View {
        Text(session.name).appTextStyle(.subhead).foregroundStyle(theme.colors.ink).lineLimit(1)
            .contentTransition(.interpolate)
    }
}

private struct SessionActions: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    @Environment(\.canvasPlace) private var canvasPlace
    let session: RuntimeSession
    let stageId: String
    let isFocused: Bool
    let projectEmbedded: Bool
    var find: (() -> Void)?
    @State private var open = false
    @State private var hovered = false

    var body: some View {
        Button { open.toggle() } label: {
            IconButtonFace(symbol: .more, size: 26, hovered: hovered, open: open)
        }
        .buttonStyle(PressScaleStyle(scale: 0.9))
        .onHover { hovered = $0 }
        .animation(theme.motion.hover, value: hovered)
        .animation(theme.motion.snappy, value: open)
        .help("Actions")
        .accessibilityLabel(Text("Actions"))
        .accessibilityIdentifier("\(stageId).actions")
        .kodosiPopover(isPresented: $open, arrowEdge: .bottom, alignment: .trailing) { menu.chromeScope() }
        .background {
            Color.clear.kodosiPopover(isPresented: Binding(get: { deps.workbench.sharingSessionId == session.id }, set: {
                if !$0 {
                    deps.workbench.sharingSessionId = nil
                }
            })) {
                SessionSharingPopover(session: session).chromeScope()
            }
        }
    }

    private var menu: some View {
        VStack(alignment: .leading, spacing: 2) {
            if let find {
                PanelMenuRow(Text("Find in chat"), icon: .symbol(.search), identifier: "\(stageId).find") {
                    open = false
                    find()
                }
                PanelMenuDivider()
            }
            if session.canControl {
                PanelMenuHeader(title: "Canvas")
                if session.changes != nil {
                    PanelMenuRow(Text(BranchChangesKey.title), icon: .symbol(.diff), identifier: "\(stageId).showChanges") {
                        deps.showChanges(session)
                        canvasPlace.show(session, .files)
                    }
                }
                PanelMenuRow(Text("Open Browser"), icon: .symbol(.browserA), identifier: "\(stageId).browser") {
                    deps.openBrowser(of: session)
                    canvasPlace.show(session, .browser)
                }
                if session.showsScreen == true {
                    PanelMenuRow(Text("Open Screen"), icon: .symbol(CanvasSymbol.screen), identifier: "\(stageId).screen") {
                        deps.openScreen(of: session)
                        canvasPlace.show(session, .screen)
                    }
                }
                PanelMenuRow(Text("Add a File…"), icon: .symbol(CanvasSymbol.addFile), identifier: "\(stageId).addFile") {
                    if deps.addFile(to: session) {
                        canvasPlace.show(session, .files)
                    }
                }
                PanelMenuDivider()
            }
            PanelMenuHeader(title: "Session")
            PanelMenuRow(Text("Minimize"), icon: .symbol(.minimize), identifier: "\(stageId).minimize") {
                deps.dismissSession(session.id)
            }
            if !projectEmbedded {
                PanelMenuRow(Text(isFocused ? "Show all" : "Zoom"),
                             icon: .symbol(isFocused ? .shrink : .expand),
                             identifier: "\(stageId).focus")
                {
                    deps.workbench.toggleFocus(session.id)
                }
            }
            if session.isOwner {
                PanelMenuRow(Text("Share…"), icon: .symbol(.share), identifier: "\(stageId).share") {
                    deps.workbench.sharingSessionId = session.id
                }
            }
            PanelMenuRow(Text("Details"), icon: .symbol(.info), identifier: "\(stageId).details") {
                deps.workbench.detailsSessionId = session.id
            }
            if session.isOwner, session.projectId != nil {
                PanelMenuRow(Text("Remove from project"), icon: .symbol(.leave),
                             identifier: "\(stageId).removeFromProject", destructive: true)
                {
                    Task {
                        do {
                            try await deps.removeFromProject(session)
                        } catch { deps.errorMessage = error.localizedDescription }
                    }
                }
            }
        }
        .padding(6).panelMenuWidth(220)
    }
}

struct DosiKeys: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    let sessionId: String
    let item: DosiItem
    let question: DosiQuestion
    @State private var hovered = false

    private var brief: Bool {
        !question.multiple && question.options.count <= 3 && question.options.allSatisfy { $0.count <= 12 }
    }

    var body: some View {
        ViewThatFits(in: .horizontal) {
            if brief {
                HStack(spacing: 4) {
                    face
                    ForEach(question.options, id: \.self) { option in
                        Button(option) { deps.dosi.answer(item, choices: [option]) }
                            .buttonStyle(.kodosi(.secondary, size: .small))
                            .accessibilityIdentifier("dosi.keys.\(AccessibilityIdentifier.token(option)).\(AccessibilityIdentifier.token(sessionId))")
                    }
                }
            }
            HStack(spacing: 4) {
                face
                Button("Answer") { deps.workbench.openDosi() }.buttonStyle(.kodosi(.tinted, size: .small))
            }
            Button { deps.workbench.openDosi() } label: {
                GhostKeyFace(lit: hovered) { DosiFace(mood: .asking, size: 16) }
            }
            .buttonStyle(PressScaleStyle(scale: 0.9))
            .onHover { hovered = $0 }
            .animation(theme.motion.hover, value: hovered)
            .help(question.question)
            .accessibilityLabel(Text("Answer"))
        }
        .accessibilityElement(children: .contain)
        .accessibilityLabel(Text(question.question))
    }

    private var face: some View {
        DosiFace(mood: .asking, size: 16).help(question.question)
    }
}
