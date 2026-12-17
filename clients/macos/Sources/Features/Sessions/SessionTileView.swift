import KodosiBridge
import KodosiDesign
import KodosiTerminalSessions
import SwiftUI

struct SessionTileView: View, Equatable {
    nonisolated static func == (lhs: Self, rhs: Self) -> Bool {
        lhs.session == rhs.session && lhs.isFocused == rhs.isFocused && lhs.projectEmbedded == rhs.projectEmbedded
    }

    private static let terminalInsets = EdgeInsets(top: 3, leading: 5, bottom: 5, trailing: 5)

    static func terminalSize(in tile: CGSize) -> CGSize {
        CGSize(
            width: tile.width - terminalInsets.leading - terminalInsets.trailing,
            height: tile.height - SessionTileHeader.height - terminalInsets.top - terminalInsets.bottom,
        )
    }

    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    @Environment(\.terminalAlone) private var alone
    @Environment(\.terminalJoined) private var joinsCanvas
    @Environment(\.canvasPlace) private var canvasPlace
    @Environment(\.terminalTileVisible) private var tileVisible
    @Environment(\.terminalStageVisible) private var stageVisible
    @Environment(\.terminalInteractionEnabled) private var interactionEnabled
    @Environment(\.tileRadius) private var radius
    let session: RuntimeSession
    let isFocused: Bool
    var projectEmbedded = false
    @State private var surfaceId = UUID()
    @State private var confirmingClose = false
    @State private var choosingOffline = false
    @State private var isClosing = false
    @State private var finding = false
    @State private var hover = TileHover()
    @State private var lit = false
    @State private var joined: AvatarStack.Person?
    @State private var joinCount = 0
    @State private var renaming = false
    @State private var inTitleBar = false

    private var isSelected: Bool {
        deps.workbench.selectedSessionId == session.id
    }

    private var showsChat: Bool {
        deps.workbench.showsChat(session)
    }

    private var headerFill: Color {
        joinsCanvas ? theme.colors.band : theme.colors.band.mix(with: theme.colors.terminal, by: lit ? 0.15 : 0.5)
    }

    private var chatKeys: Int? {
        isSelected && showsChat && !renaming && interactionEnabled && stageVisible && tileVisible
            ? deps.workbench.picks : nil
    }

    var body: some View {
        let viewers = deps.viewers(of: session)
        VStack(spacing: 0) {
            SessionTileHeader(
                session: session, isFocused: isFocused, projectEmbedded: projectEmbedded, inTitleBar: inTitleBar,
                hover: hover, lit: lit, viewers: viewers, fill: headerFill, isClosing: isClosing,
                renaming: $renaming, find: showsChat && !session.showsChatProgress ? { finding.toggle() } : nil,
                select: select, close: askToClose,
            )
            .background {
                if !joinsCanvas {
                    UnevenRoundedRectangle(topLeadingRadius: radius, topTrailingRadius: radius, style: .continuous)
                        .fill(headerFill)
                }
            }
            .onGeometryChange(for: CGFloat.self) { $0.frame(in: .global).minY } action: { inTitleBar = $0 < Metrics.titleBarHeight }
            terminal.frame(maxWidth: .infinity, maxHeight: .infinity).padding(Self.terminalInsets)
            if session.hasDesktopRun {
                DesktopStrip(DesktopTools(session, store: deps.canvas)).padding(.horizontal, 5)
            }
        }
        .sessionTile(radius: radius, selected: lit && !projectEmbedded && !alone, shown: !joinsCanvas,
                     fill: showsChat ? theme.colors.chat : nil)
        .dosiTouch(deps.dosiTouches[session.id] ?? DosiTouch(), radius: radius)
        .overlay(alignment: .topTrailing) {
            if let joined {
                JoinCard(person: joined)
                    .padding(.top, 44).padding(.trailing, 12)
                    .transition(.opacity.combined(with: .offset(y: -8)).combined(with: .scale(scale: 0.96, anchor: .topTrailing)))
                    .allowsHitTesting(false)
            }
        }
        .onHover { inside in withAnimation(theme.motion.hover) { hover.inside = inside } }
        .onChange(of: isSelected) { _, selected in
            withAnimation(theme.motion.snappy) { lit = selected }
        }
        .onChange(of: deps.canvas.watchingWindow(session)) { _, watching in
            if watching {
                canvasPlace.show(session, nil)
            } else if canvasPlace.open == session.id, !deps.canvas.showsSomething(session) {
                canvasPlace.hide()
            }
        }
        .onChange(of: deps.workbench.closeRequest) { _, id in
            guard id == session.id,
                  projectEmbedded ? deps.workbench.section == .projects : deps.workbench.section == .sessions
            else { return }
            deps.workbench.closeRequest = nil
            askToClose()
        }
        .onChange(of: deps.workbench.findRequest) { _, id in
            guard id == session.id,
                  projectEmbedded ? deps.workbench.section == .projects : deps.workbench.section == .sessions
            else { return }
            deps.workbench.findRequest = nil
            if showsChat, !session.showsChatProgress { finding.toggle() }
        }
        .onAppear {
            lit = isSelected
        }
        .onChange(of: viewers.map(\.id)) { old, new in
            guard let added = new.first(where: { !old.contains($0) }), let person = viewers.first(where: { $0.id == added }) else { return }
            withAnimation(theme.motion.spring) { joined = person }
            joinCount += 1
        }
        .task(id: joinCount) {
            guard joinCount > 0 else { return }
            try? await Task.sleep(for: .seconds(3.6))
            guard !Task.isCancelled else { return }
            withAnimation(theme.motion.soft) { joined = nil }
        }
        .onDisappear {
            deps.terminalFocus.release(surfaceId: surfaceId)
            deps.terminalFocus.registerRevoker(surfaceId: surfaceId, revoker: nil)
        }
        .confirmationDialog("Close \(session.name)?", isPresented: $confirmingClose, titleVisibility: .visible) {
            Button("Close", role: .destructive) { closeSession() }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("Its programs stop.")
        }
        .offlineChoice($choosingOffline, for: [session])
    }

    @ContentBuilder
    private var terminal: some View {
        if !session.isConnected, session.unreachable(online: deps.account.online) {
            SessionStateCard(
                symbol: .offline, title: String(localized: "Offline"),
                message: String(localized: "The session opens when the connection is back."), working: false,
            ) {
                Button("Try again") { deps.account.retryConnection() }
                    .buttonStyle(.kodosi(.primary))
                    .accessibilityIdentifier("\(AccessibilityIdentifier.stageSession(session.id)).unreachable.retry")
            }
        } else if !session.isConnected {
            let away = session.status == .offline && session.connectionState != .blocked
            let power = away ? session.hostDeviceId.flatMap { deps.power.computers[$0] } : nil
            SessionStateCard(
                symbol: session.connectionState == .blocked ? .lock : .offline,
                title: session.statusLabel,
                message: away ? power?.problem ?? String(localized: "The session opens when its computer is back.") : session.message,
                working: session.connectionState == .connecting || power?.busy == .waking,
            ) {
                if session.connectionState == .offline, !away {
                    Button("Connect") { deps.activateSession(session.id) }
                        .buttonStyle(.kodosi(.primary))
                        .accessibilityIdentifier("\(AccessibilityIdentifier.stageSession(session.id)).connect")
                } else if session.connectionState == .blocked {
                    Button("Open devices") { deps.workbench.showAccount() }
                } else if let power, power.away == .asleep {
                    if power.localNetworkRefused == true {
                        Button("Open System Settings") { Privacy.open(.localNetwork) }
                            .accessibilityIdentifier("\(AccessibilityIdentifier.stageSession(session.id)).localNetwork")
                    }
                    Button(power.canWake ? "Wake" : "Waking…") { deps.power.wake(power.deviceId) }
                        .buttonStyle(.kodosi(.primary))
                        .disabled(!power.canWake)
                        .accessibilityIdentifier("\(AccessibilityIdentifier.stageSession(session.id)).wake")
                }
            }
        } else {
            let manager = deps.terminalManager
            let managed = manager.session(for: session.id)
            let state = manager.renderState(for: session.id)
            let chatting = showsChat
            ZStack {
                screen(manager: manager, managed: managed, state: state)
                    .opacity(chatting ? 0 : 1).allowsHitTesting(!chatting).accessibilityHidden(chatting)
                    .environment(\.terminalTileVisible, tileVisible && !chatting)
                if session.showsChatProgress {
                    ProgressCaption(text: session.startingChat == true ? String(localized: "Starting…") : session.statusLabel)
                } else if chatting {
                    let chat = deps.canvas.chat(session.id)
                    let openCanvas: (CanvasShown) -> Void = { deps.openCanvas($0, of: session) }
                    SessionChatView(chat: chat, agent: session.agent, me: deps.account.userId,
                                    otherComputer: session.otherComputer, canvas: session.canvas,
                                    openCanvas: openCanvas,
                                    names: [session.name, session.projectName, session.folderName].compactMap(\.self),
                                    keys: chatKeys, canChangeModel: session.canControl && session.programLive != nil,
                                    openSession: openSession, finding: $finding)
                    {
                        deps.pickFace(.terminal, for: session.id)
                    } modelKey: { name, effort, open in
                        ChatModelKey(session: session, name: name, effort: effort, open: open)
                    }
                    .chatDrop(chat)
                    .transformEnvironment(\.onScreen) { $0 = $0 && tileVisible && stageVisible }
                    .environment(\.chatTakesKeys, (projectEmbedded || isSelected) && interactionEnabled && stageVisible && tileVisible && !deps.workbench.dosiComposing)
                }
            }
        }
    }

    private func openSession(_ id: String) {
        deps.activateSession(id)
    }

    private func screen(manager: TerminalSessionManager, managed: ManagedTerminalSession, state: TerminalRenderState) -> some View {
        VStack(spacing: 0) {
            surface(manager: manager, managed: managed, state: state)
            if let message = manager.inputError(for: session.id) {
                HStack(spacing: 8) {
                    Circle().fill(theme.colors.caution).frame(width: 6, height: 6)
                    Text(message).appTextStyle(.footnote).foregroundStyle(theme.colors.ink)
                    Spacer()
                    Button("Dismiss") { manager.clearInputError(for: session.id) }.buttonStyle(.kodosi(.ghost, size: .small))
                }
                .padding(.leading, 12).padding(.trailing, 4).frame(height: 34)
                .raised(Radius.sm, fill: theme.colors.raised)
                .padding(.top, 5)
            }
            let outside = session.programOutside == true && session.kind == .local && !deps.workbench.notedOutside.contains(session.id)
            let programNote = !outside && session.kind == .local && session.face == nil
                ? session.programNote.flatMap { deps.workbench.dismissedNotes[session.id] != $0 ? $0 : nil }
                : nil
            if outside {
                SessionNote(
                    text: Text("\(session.agent.label) started by hand doesn't see Kodosi. Start it from Kodosi next time."),
                    identifier: "\(AccessibilityIdentifier.stageSession(session.id)).outside",
                    lineLimit: 2,
                    selectable: false,
                ) {
                    deps.workbench.notedOutside.insert(session.id)
                }
                .padding(.top, 5)
            } else if let note = programNote {
                SessionNote(
                    text: Text(verbatim: note),
                    identifier: "\(AccessibilityIdentifier.stageSession(session.id)).note",
                    lineLimit: 3,
                    selectable: true,
                ) {
                    deps.workbench.dismissedNotes[session.id] = note
                }
                .padding(.top, 5)
            }
        }
    }

    private func surface(manager: TerminalSessionManager, managed: ManagedTerminalSession, state: TerminalRenderState) -> some View {
        ZStack {
            TerminalSurfaceWrapper(
                renderer: managed.renderer, sessionId: session.id, sessionName: session.name, token: managed.token,
                isFocused: isSelected && state == .rendered && !renaming,
                allowsInput: session.canControl && state == .rendered,
                asksBeforeClipboardRead: !session.isOwner,
                otherComputer: session.otherComputer,
                isSurfaceVisible: state == .rendered,
            ) {
                select()
            } onFocusChange: { focused in
                if focused, session.canControl {
                    deps.terminalFocus.acquire(
                        sessionId: session.id, runtimeIncarnationId: session.incarnationId,
                        subscriptionId: managed.token.subscriptionId,
                        subscriptionGeneration: managed.token.subscriptionGeneration, surfaceId: surfaceId,
                    )
                    deps.typeAhead.deliver(to: session.id)
                } else {
                    deps.terminalFocus.release(surfaceId: surfaceId)
                }
            } registerFocusRevoker: { revoker in
                deps.terminalFocus.registerRevoker(surfaceId: surfaceId, revoker: revoker)
            }
            .id(managed.token.subscriptionId)
            .accessibilityHidden(state != .rendered)
            switch state {
            case .rendered:
                if managed.reflow.waiting, stageVisible, tileVisible, !showsChat {
                    TerminalPlaceholder()
                }
            case .connecting: ConnectingCard()
            case let .closed(message):
                failure(message: message ?? String(localized: "The session closed."), manager: manager)
            case let .failed(message):
                failure(message: message, manager: manager)
            }
        }
        .overlay(alignment: .top) {
            let waits = session.waitsForConnection && state == .rendered
            ZStack {
                if waits {
                    ReconnectingNotice(identifier: "terminal.reconnecting")
                }
            }
            .padding(10)
            .animation(theme.motion.spring, value: waits)
        }
        .overlay(alignment: .bottomTrailing) {
            let file = manager.file(for: session.id)
            ZStack {
                if let file, let computer = session.otherComputer {
                    FileNotice(name: file.name, computer: computer, fraction: file.fraction, arrived: file.arrived)
                        .padding(10)
                        .transition(.opacity.combined(with: .offset(y: 8))
                            .combined(with: .scale(scale: 0.96, anchor: .bottomTrailing)))
                }
            }
            .animation(theme.motion.spring, value: file == nil)
            .allowsHitTesting(false)
        }
    }

    private func failure(message: String, manager: TerminalSessionManager) -> some View {
        SessionStateCard(symbol: .boltOff, title: String(localized: "This session is not available"), message: message, working: false) {
            Button("Try again") {
                deps.terminalFocus.releaseSession(sessionId: session.id)
                manager.retryTerminal(sessionId: session.id)
            }
            .buttonStyle(.kodosi(.primary))
            .accessibilityIdentifier("\(AccessibilityIdentifier.stageSession(session.id)).terminal.retry")
        }
        .background(theme.colors.terminal)
    }

    private func select() {
        deps.workbench.selectSession(session.id)
    }

    private func askToClose() {
        if session.hostOffline {
            choosingOffline = true
        } else {
            confirmingClose = true
        }
    }

    private func closeSession() {
        isClosing = true
        Task {
            await deps.close(session)
            isClosing = false
        }
    }
}

private struct TerminalPlaceholder: View {
    @Environment(\.theme) private var theme

    var body: some View {
        theme.colors.terminal
            .overlay {
                Capsule()
                    .fill(theme.colors.inkMuted.opacity(0.28))
                    .frame(width: 44, height: 3)
                    .shimmer()
            }
            .clipped()
            .accessibilityHidden(true)
            .transaction { $0.animation = nil }
    }
}

private struct ConnectingCard: View {
    @Environment(\.theme) private var theme
    @State private var late = false

    var body: some View {
        ZStack {
            if late {
                SessionStateCard(symbol: nil, title: String(localized: "Connecting"), message: nil, working: true) { EmptyView() }
                    .accessibilityLabel(Text("Connecting to the session"))
                    .background(theme.colors.terminal)
            } else {
                TerminalPlaceholder()
            }
        }
        .task {
            try? await Task.sleep(for: .milliseconds(300))
            late = !Task.isCancelled
        }
    }
}

private struct JoinCard: View {
    @Environment(\.theme) private var theme
    let person: AvatarStack.Person

    var body: some View {
        HStack(spacing: 9) {
            PersonAvatar(name: person.name, key: person.id, size: 26)
            VStack(alignment: .leading, spacing: 1) {
                Text("\(person.name) joined").appTextStyle(.subhead).foregroundStyle(theme.colors.ink)
                Text("Full control").appTextStyle(.caption).foregroundStyle(theme.colors.inkMuted)
            }
        }
        .padding(.leading, 9).padding(.trailing, 14).frame(height: 44)
        .raised(Radius.lg, fill: theme.colors.lifted, elevation: .floating)
        .accessibilityElement(children: .combine)
    }
}

private struct SessionNote: View {
    @Environment(\.theme) private var theme
    let text: Text
    let identifier: String
    let lineLimit: Int
    let selectable: Bool
    let dismiss: () -> Void

    var body: some View {
        HStack(spacing: 8) {
            if selectable {
                text.appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted).lineLimit(lineLimit)
                    .textSelection(.enabled)
            } else {
                text.appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted).lineLimit(lineLimit)
            }
            Spacer(minLength: 4)
            IconButton(title: "Dismiss", symbol: .close, identifier: "\(identifier).dismiss",
                       size: 22, action: dismiss)
        }
        .padding(.leading, 12).padding(.trailing, 6).padding(.vertical, 6).frame(minHeight: 34)
        .background(theme.colors.raised, in: RoundedRectangle(cornerRadius: Radius.sm, style: .continuous))
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier(identifier)
    }
}
