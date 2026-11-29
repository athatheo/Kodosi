import KodosiBridge
import KodosiDesign
import SwiftUI

struct SessionTileHeader: View {
    static let height: CGFloat = 38

    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    @Environment(\.canvasPlace) private var canvasPlace
    let session: RuntimeSession
    let isFocused: Bool
    let projectEmbedded: Bool
    let showsActions: Bool
    let viewers: [AvatarStack.Person]
    let isClosing: Bool
    @Binding var renaming: Bool
    let select: () -> Void
    let close: () -> Void

    private var stageId: String {
        AccessibilityIdentifier.stageSession(session.id)
    }

    private var canvasOpen: Bool {
        canvasPlace.open == session.id
    }

    var body: some View {
        HStack(spacing: 9) {
            if projectEmbedded {
                TerminalLocation(host: session.hostLabel, glyph: "folder", name: session.folderName)
                    .help(session.workingDir ?? session.hostLabel)
                    .layoutPriority(1)
                if session.activity != nil || session.progress != nil {
                    SessionActivityText(session: session).appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
                        .help(session.activity ?? "")
                }
            } else {
                AgentMark(session: session, size: 20, activity: session.mark(rested: .awake))
                TerminalName(session: session, renaming: $renaming, select: select, identifier: "\(stageId).name")
                    .layoutPriority(2)
                if session.activity != nil || session.progress != nil {
                    SessionActivityText(session: session).appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
                        .help(session.activity ?? "")
                }
                if session.workingHelpers > 0 {
                    HelperMarks(session: session).transition(AnyTransition.pop)
                }
                if let sign = deps.sign(of: session) {
                    StatusSign(form: sign).transition(AnyTransition.pop)
                }
                if let place = session.place {
                    TerminalLocation(host: session.kind == .remote ? session.hostLabel : nil, glyph: PlaceGlyph.symbol(for: place.kind), name: place.name)
                        .help(session.placeLabel ?? session.hostLabel)
                        .layoutPriority(1)
                } else if session.kind == .remote {
                    TerminalLocation(host: session.hostLabel, glyph: "folder", name: nil).layoutPriority(1)
                }
            }
            if let changes = session.changes {
                BranchChangesKey(changes: changes) { deps.showChanges(session) }
                    .accessibilityIdentifier("\(stageId).changes")
            }
            Color.clear.frame(minWidth: 4, maxWidth: .infinity).titleBarGap().layoutPriority(-1)
            if deps.workbench.dosiOn, let (item, question) = deps.dosi.question(forTerminal: session) {
                DosiKeys(sessionId: session.id, item: item, question: question).transition(AnyTransition.pop)
            }
            if session.offersContinue {
                Button("Continue") { deps.continueTask(session) }
                    .buttonStyle(.kodosi(.secondary, size: .small))
                    .accessibilityIdentifier("\(stageId).continue")
                    .transition(AnyTransition.pop)
            }
            status
            if session.face != nil || face.wrappedValue == .chat {
                TerminalFaceSwitch(face: face, identifier: "\(stageId).face").transition(AnyTransition.pop)
            }
            AvatarStack(people: viewers, size: 20, limit: 3, ring: theme.colors.terminal)
                .help(viewers.isEmpty ? "" : String(localized: "Here now: \(viewers.map(\.name).joined(separator: ", "))"))
            if session.canvas != nil, !canvasOpen {
                CanvasDock(session: session, store: deps.canvas, chosen: nil, flight: canvasPlace.flight, identifier: "\(stageId).canvas") { section in
                    canvasPlace.show(session, section)
                }
                .transition(AnyTransition.pop)
            }
            actions
        }
        .padding(.leading, 11).padding(.trailing, canvasOpen ? 6 + CanvasBody.clearance : 6).frame(height: Self.height)
    }

    private var face: Binding<TerminalFace> {
        Binding {
            session.shownFace(deps.workbench.faces[session.id])
        } set: { face in
            select()
            deps.workbench.pickFace(face, for: session.id, over: session.face)
        }
    }

    @ContentBuilder
    private var status: some View {
        if deps.unreachable(session), session.isConnected {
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
                if let power, power.canWake || power.busy == .waking {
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

    private var actions: some View {
        HStack(spacing: 0) {
            TerminalActions(session: session, stageId: stageId)
            if !canvasOpen {
                IconButton(title: "Minimize", symbol: "minus", identifier: "\(stageId).minimize", size: 26) {
                    deps.dismissSession(session.id)
                }
            }
            if !projectEmbedded, !canvasOpen {
                IconButton(title: isFocused ? "Show all" : "Zoom",
                           symbol: isFocused ? "arrow.down.right.and.arrow.up.left" : "arrow.up.left.and.arrow.down.right",
                           identifier: "\(stageId).focus", size: 26)
                {
                    deps.workbench.toggleFocus(session.id)
                }
            }
            IconButton(title: "Close terminal", symbol: "xmark", identifier: "\(stageId).close", size: 26, destructive: true, action: close)
                .disabled(!session.canClose || isClosing)
        }
        .opacity(showsActions ? 1 : 0.28)
    }
}

private struct TerminalName: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    let session: RuntimeSession
    @Binding var renaming: Bool
    let select: () -> Void
    let identifier: String
    @State private var draft = ""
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
            .accessibilityHint(Text("Renames the terminal"))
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

private struct TerminalActions: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    @Environment(\.canvasPlace) private var canvasPlace
    let session: RuntimeSession
    let stageId: String
    @State private var open = false
    @State private var hovered = false
    @State private var flyout: AgentActions.Flyout?

    var body: some View {
        Button { open.toggle() } label: {
            ActionsKey(lit: open || hovered)
        }
        .buttonStyle(PressScaleStyle(scale: 0.9))
        .onHover { hovered = $0 }
        .animation(theme.motion.hover, value: hovered)
        .help("Actions")
        .accessibilityLabel(Text("Actions"))
        .accessibilityIdentifier("\(stageId).actions")
        .kodosiPopover(isPresented: $open, arrowEdge: .bottom, alignment: .trailing) { menu.chromeScope() }
        .onChange(of: open) { _, open in
            if !open {
                flyout = nil
            }
        }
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
            if session.atPrompt, !deps.launcher.installed.isEmpty {
                PanelMenuHeader(title: "Start an agent")
                ForEach(deps.launcher.installed) { info in
                    PanelMenuRow(Text(info.kind.label), icon: .agent(info.kind), identifier: "\(stageId).start.\(info.agent)") {
                        deps.start(info.agent, in: session)
                    }
                }
                PanelMenuDivider()
            }
            if session.canControl, let live = session.programLive {
                AgentActions(session: session, agent: AgentKind(program: session.program), live: live, stageId: stageId, flyout: $flyout)
            }
            if session.canControl {
                PanelMenuHeader(title: "Canvas")
                PanelMenuRow(Text("Open Browser"), icon: .symbol("globe"), identifier: "\(stageId).browser") {
                    deps.openBrowser(of: session)
                    canvasPlace.show(session, .browser)
                }
                .closesFlyout($flyout)
                if session.showsScreen {
                    PanelMenuRow(Text("Open Screen"), icon: .symbol(CanvasSymbol.screen), identifier: "\(stageId).screen") {
                        deps.openScreen(of: session)
                        canvasPlace.show(session, .screen)
                    }
                    .closesFlyout($flyout)
                }
                PanelMenuRow(Text("Add a File…"), icon: .symbol(CanvasSymbol.addFile), identifier: "\(stageId).addFile") {
                    if deps.addFile(to: session) {
                        canvasPlace.show(session, .files)
                    }
                }
                .closesFlyout($flyout)
                PanelMenuDivider()
            }
            PanelMenuHeader(title: "Terminal")
            if session.isOwner {
                PanelMenuRow(Text("Share…"), icon: .symbol("person.badge.plus"), identifier: "\(stageId).share") {
                    deps.workbench.sharingSessionId = session.id
                }
                .closesFlyout($flyout)
            }
            PanelMenuRow(Text("Details"), icon: .symbol("info.circle"), identifier: "\(stageId).details") {
                deps.workbench.detailsSessionId = session.id
            }
            .closesFlyout($flyout)
            if session.isOwner, session.projectId != nil {
                PanelMenuRow(Text("Remove from project"), icon: .symbol("rectangle.portrait.and.arrow.right"),
                             identifier: "\(stageId).removeFromProject", destructive: true)
                {
                    Task {
                        do {
                            try await deps.removeFromProject(session)
                        } catch { deps.errorMessage = error.localizedDescription }
                    }
                }
                .closesFlyout($flyout)
            }
        }
        .padding(6).panelMenuWidth(220)
    }
}

struct DosiKeys: View {
    @Environment(AppDependencies.self) private var deps
    let sessionId: String
    let item: DosiItem
    let question: DosiQuestion

    private var brief: Bool {
        !question.multiple && question.options.count <= 3 && question.options.allSatisfy { $0.count <= 12 }
    }

    var body: some View {
        HStack(spacing: 4) {
            DosiFace(mood: .asking, size: 16).help(question.question)
            if brief {
                ForEach(question.options, id: \.self) { option in
                    Button(option) { deps.answerDosi(item, [option]) }
                        .buttonStyle(.kodosi(.secondary, size: .small))
                        .accessibilityIdentifier("dosi.keys.\(AccessibilityIdentifier.token(option)).\(AccessibilityIdentifier.token(sessionId))")
                }
            } else {
                Button("Answer") { deps.workbench.openDosi() }.buttonStyle(.kodosi(.tinted, size: .small))
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityLabel(Text(question.question))
    }
}
