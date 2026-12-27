import AppKit
import KodosiBridge
import KodosiDesign
import KodosiTerminal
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
    @State private var askingToClose = false
    @State private var isClosing = false
    @State private var finding = false
    @State private var hover = TileHover()
    @State private var lit = false
    @State private var renaming = false
    @State private var inTitleBar = false

    private var isSelected: Bool {
        deps.stage.selected == session.id
    }

    private var showsChat: Bool {
        session.showsChat
    }

    private var headerFill: Color {
        joinsCanvas ? theme.colors.band : theme.colors.band.mix(with: theme.colors.terminal, by: lit ? 0.15 : 0.5)
    }

    private var chatInteractive: Bool {
        !renaming && interactionEnabled && stageVisible && tileVisible
    }

    private var chatKeys: Int? {
        isSelected && chatInteractive ? deps.stage.keyRequest : nil
    }

    var body: some View {
        let viewers = deps.viewers(of: session)
        VStack(spacing: 0) {
            SessionTileHeader(
                session: session, isFocused: isFocused, projectEmbedded: projectEmbedded, inTitleBar: inTitleBar,
                hover: hover, lit: lit, viewers: viewers, fill: headerFill, isClosing: isClosing,
                renaming: $renaming, find: showsChat && !session.showsChatProgress ? { finding.toggle() } : nil,
                select: select, close: { askingToClose = true },
            )
            .background {
                if !joinsCanvas {
                    UnevenRoundedRectangle(topLeadingRadius: radius, topTrailingRadius: radius, style: .continuous)
                        .fill(headerFill)
                }
            }
            .onGeometryChange(for: CGFloat.self) { $0.frame(in: .global).minY } action: { inTitleBar = $0 < Metrics.titleBarHeight }
            terminal.frame(maxWidth: .infinity, maxHeight: .infinity).padding(Self.terminalInsets)
            if session.window != nil {
                DesktopStrip(DesktopTools(session, store: deps.canvas)).padding(.horizontal, 5)
            }
        }
        .sessionTile(radius: radius, selected: lit && !projectEmbedded && !alone, shown: !joinsCanvas,
                     fill: showsChat ? theme.colors.chat : nil)
        .dosiTouch(deps.dosiTouches[session.id], radius: radius)
        .overlay(alignment: .topTrailing) {
            JoinCard(joined: session.joined, viewers: viewers).padding(.top, 44).padding(.trailing, 12)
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
        .onChange(of: deps.workbench.request) { _, request in
            guard deps.workbench.section == (projectEmbedded ? .projects : .sessions) else { return }
            switch request {
            case .close(session.id): askingToClose = true
            case .find(.session(session.id)): if showsChat, !session.showsChatProgress { finding.toggle() }
            default: return
            }
            deps.workbench.request = nil
        }
        .onAppear {
            lit = isSelected
        }
        .onDisappear { deps.sessions.live[session.id]?.unfocus(by: surfaceId) }
        .asksToClose(session, $askingToClose, canvas: deps.canvas, close: closeSession)
    }

    @ContentBuilder
    private var terminal: some View {
        if !session.isConnected, let cover = SessionCover.of(session, in: deps) {
            card(cover)
        } else {
            let live = deps.sessions.live.terminal(of: session.id)
            let chatting = showsChat
            ZStack {
                screen(live)
                    .opacity(chatting ? 0 : 1).allowsHitTesting(!chatting).accessibilityHidden(chatting)
                    .environment(\.terminalTileVisible, tileVisible && !chatting)
                if session.showsChatProgress {
                    ProgressCaption(text: session.startingChat == true ? String(localized: "Starting…") : session.statusLabel)
                } else if chatting {
                    chatView
                }
            }
            .overlay(alignment: .top) {
                let waits = session.waitsForConnection && (chatting || live.state == .rendered)
                ZStack {
                    if waits {
                        ReconnectingNotice(identifier: "terminal.reconnecting")
                    }
                }
                .padding(10)
                .animation(theme.motion.spring, value: waits)
            }
        }
    }

    private var chatView: some View {
        let chat = deps.chats.chat(session.id)
        let inUse = (projectEmbedded || isSelected) && chatInteractive
        return SessionChatView(chat: chat, agent: session.agent, me: deps.account.userId,
                               links: deps.stageLinks(of: session), canvas: session.canvas,
                               openCanvas: { deps.openCanvas($0, of: session) },
                               names: [session.name, session.projectName, session.folderName].compactMap(\.self),
                               keys: chatKeys, canChangeModel: session.changesAgent,
                               openSession: openSession, selectChat: selectChat, finding: $finding)
        {
            deps.pick(.terminal, of: session)
        } modelKey: { facts, open in
            ChatModelKey(session: session, facts: facts, open: open)
        } barKey: {
            if let target = MeetingTarget(session) {
                MeetingKey(target: target)
            }
        }
        .chatDrop(chat)
        .transformEnvironment(\.onScreen) { $0 = $0 && tileVisible && stageVisible }
        .environment(\.chatInUse, inUse)
        .transformEnvironment(\.takesKeys) { $0 = $0 && inUse }
    }

    private func selectChat() {
        guard chatInteractive else { return }
        deps.workbench.keyboard.stopWriting()
        if !projectEmbedded, !isSelected { select() }
        deps.keys.give(to: session.id)
    }

    private func openSession(_ id: String) {
        deps.opener.open(id)
    }

    private func screen(_ live: LiveTerminal) -> some View {
        VStack(spacing: 0) {
            surface(live)
            if let message = live.inputError {
                CautionNote(message: message, identifier: "\(AccessibilityIdentifier.stageSession(session.id)).input") { live.inputError = nil }
                    .padding(.top, 5)
            }
            let outside = session.programOutside == true && session.kind == .local && !deps.workbench.dismissed.outside.contains(session.id)
            let programNote = !outside && session.kind == .local && session.face == nil
                ? session.programNote.flatMap { deps.workbench.dismissed.notes[session.id] != $0 ? $0 : nil }
                : nil
            if outside {
                SessionNote(
                    text: Text("\(session.agent.label) started by hand doesn't see Kodosi. Start it from Kodosi next time."),
                    identifier: "\(AccessibilityIdentifier.stageSession(session.id)).outside",
                    lineLimit: 2,
                ) {
                    deps.workbench.dismissed.outside.insert(session.id)
                }
                .padding(.top, 5)
            } else if let note = programNote {
                SessionNote(
                    text: Text(verbatim: note),
                    identifier: "\(AccessibilityIdentifier.stageSession(session.id)).note",
                    lineLimit: 3,
                ) {
                    deps.workbench.dismissed.notes[session.id] = note
                }
                .padding(.top, 5)
            }
        }
    }

    private func surface(_ live: LiveTerminal) -> some View {
        let state = live.state
        let takesKeys = session.canControl && state == .rendered
        return ZStack {
            TerminalSurfaceWrapper(
                renderer: live.renderer, sessionId: session.id, sessionName: session.name, connection: live.connection,
                isFocused: isSelected && state == .rendered && !renaming,
                focusRequest: isSelected ? deps.stage.keyRequest : 0,
                picks: deps.stage.picks,
                allowsInput: takesKeys,
                asksBeforeClipboardRead: !session.isOwner,
                links: deps.stageLinks(of: session),
                isSurfaceVisible: state == .rendered,
            ) {
                select()
            } onFocusChange: { focused, returning in
                if focused, session.canControl {
                    live.focus(by: surfaceId, returning: returning)
                    deps.keys.give(to: session.id)
                } else {
                    live.unfocus(by: surfaceId)
                }
            }
            .id(live.connection.view)
            .onChange(of: takesKeys) { _, takes in
                if !takes { deps.keys.lose(at: session.id) }
            }
            .accessibilityHidden(state != .rendered)
            switch state {
            case .rendered:
                if live.reflow.waiting, stageVisible, tileVisible, !showsChat {
                    TerminalPlaceholder()
                }
            case .connecting: ConnectingCard()
            case let .closed(message): card(.unavailable(message))
            case let .failed(message): card(.unavailable(message))
            }
        }
        .overlay(alignment: .bottomTrailing) {
            let file = live.file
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

    private func card(_ cover: SessionCover) -> some View {
        SessionCoverCard(cover, of: session, identifier: AccessibilityIdentifier.stageSession(session.id),
                         connect: { deps.opener.open(session.id) }, retry: { deps.sessions.live.restart(session.id) },
                         openSettings: { Privacy.open(.localNetwork) }, openDevices: { deps.workbench.showAccount() })
    }

    private func select() {
        deps.stage.select(session.id, inTile: true)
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
                SessionStateCard(symbol: nil, title: String(localized: "Connecting"), working: true)
                    .accessibilityLabel(Text("Connecting to the session"))
                    .background(theme.colors.terminal)
            } else {
                TerminalPlaceholder()
            }
        }
        .turns($late, to: true, after: .milliseconds(300))
    }
}

/// Says for a moment that someone came to look at the session.
private struct JoinCard: View {
    private static let stays: TimeInterval = 3.6

    @Environment(\.theme) private var theme
    let joined: SessionJoin?
    let viewers: [AvatarStack.Person]
    @State private var shown = false

    var body: some View {
        ZStack {
            if shown, let person = viewers.first(where: { $0.id == joined?.userId }) {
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
                .transition(.opacity.combined(with: .offset(y: -8)).combined(with: .scale(scale: 0.96, anchor: .topTrailing)))
            }
        }
        .allowsHitTesting(false)
        .task(id: joined) {
            // The engine of this device sets the time, so one from before the tile appeared has run out.
            let left = joined.map { min(Self.stays + $0.date.timeIntervalSinceNow, Self.stays) } ?? 0
            withAnimation(theme.motion.spring) { shown = left > 0 }
            guard left > 0 else { return }
            try? await Task.sleep(for: .seconds(left))
            if !Task.isCancelled {
                withAnimation(theme.motion.soft) { shown = false }
            }
        }
    }
}

private struct SessionNote: View {
    @Environment(\.theme) private var theme
    let text: Text
    let identifier: String
    let lineLimit: Int
    let dismiss: () -> Void

    var body: some View {
        HStack(spacing: 8) {
            text.appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted).lineLimit(lineLimit).textSelection(.enabled)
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
