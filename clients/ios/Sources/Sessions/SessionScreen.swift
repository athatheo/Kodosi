import GameController
import KodosiBridge
import KodosiDesign
import KodosiTerminal
import KodosiTerminalSessions
import SwiftUI

struct SessionScreen: View {
    @Environment(AppModel.self) private var model
    let sessionId: String

    var body: some View {
        SessionScreenContent(store: model.sessions, lock: model.lock, sessionId: sessionId)
            .id(sessionId)
            .onDisappear { model.push.askOnce() }
    }
}

private struct TerminalLiveKey: Equatable {
    let connected: Bool
    let canControl: Bool
    let incarnation: String?
    let rendered: Bool
    let replacement: String?
}

private struct SessionScreenContent: View {
    @Environment(AppModel.self) private var model
    @Environment(\.theme) private var theme
    @Environment(\.scenePhase) private var scenePhase
    @Environment(\.dismiss) private var dismiss
    @Environment(\.openRoute) private var openRoute
    @Environment(\.verticalSizeClass) private var verticalSizeClass
    @Environment(\.accessibilityVoiceOverEnabled) private var voiceOver
    @State private var controller: SessionController
    @State private var prompt: SessionPrompt?
    @State private var showsSharing = false
    @State private var canvasOpen = false
    @State private var arrival: CanvasNews?
    @State private var addingFile = false
    @State private var finding = false
    @State private var keyboard = TerminalKeyboard(hardware: GCKeyboard.coalesced != nil)
    @FocusState private var composing: Bool

    init(store: SessionStore, lock: AppLock, sessionId: String) {
        _controller = State(initialValue: SessionController(sessionId: sessionId, store: store, lock: lock))
    }

    private var compact: Bool {
        verticalSizeClass == .compact
    }

    private var keyboardAllowed: Bool {
        controller.allowsKeyboard && !canvasOpen
    }

    private var input: TerminalInput {
        keyboard.input(composing: composing)
    }

    private var inputActions: TerminalInputActions {
        TerminalInputActions(
            type: {
                keyboard.type()
                composing = false
            },
            compose: {
                keyboard.compose()
            },
            hide: {
                keyboard.hide()
                composing = false
                UIApplication.shared.sendAction(#selector(UIResponder.resignFirstResponder), to: nil, from: nil, for: nil)
            },
        )
    }

    private var chatting: Bool {
        controller.session?.shownFace == .chat
    }

    private var chatKeys: Int? {
        keyboard.focusesTerminal(composing: composing) && keyboardAllowed ? 0 : nil
    }

    private var face: Binding<SessionFace> {
        Binding {
            chatting ? .chat : .terminal
        } set: { face in
            model.sessions.pick(face, of: controller.sessionId)
        }
    }

    private var liveKey: TerminalLiveKey {
        let session = controller.session
        return TerminalLiveKey(
            connected: session?.isConnected == true,
            canControl: session?.canControl == true,
            incarnation: session?.incarnationId,
            rendered: controller.renderState == .rendered,
            replacement: controller.replacement?.id,
        )
    }

    var body: some View {
        let session = controller.session
        let header = input.showsHeader(compact: compact) || chatting
        VStack(spacing: 0) {
            stage(session)
                .padding(.horizontal, chatting ? 0 : compact ? 6 : 10)
                .padding(.top, header ? 6 : 2)
                .padding(.bottom, session == nil || chatting ? 10 : 0)
            if let session, session.hasDesktopRun {
                DesktopStrip(DesktopTools(session, store: model.sessions.canvas)).padding(.horizontal, 8)
            }
            if let session, !chatting {
                TerminalControls(
                    controller: controller, session: session, input: input, compact: compact, composing: $composing,
                    actions: inputActions, goOn: { model.sessions.continueTask(session) },
                    menu: input.showsHeader(compact: compact)
                        ? nil
                        : SessionMenu(session: session, prompt: $prompt, showsSharing: $showsSharing, capped: true,
                                      interrupt: controller.interrupt)
                        {
                            openBrowser(of: session)
                        } openScreen: {
                            openScreen(of: session)
                        } addFile: {
                            addingFile = true
                        },
                )
                .terminalScope(session.terminalLook)
            }
        }
        .background(theme.colors.surface)
        .toolbar(header ? .visible : .hidden, for: .navigationBar)
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .principal) {
                if let session {
                    SessionTitle(
                        session: session, system: model.power.system(of: session.hostDeviceId), sign: model.sessions.sign(of: session),
                        unreachable: session.unreachable(online: model.account.online),
                        rename: session.isOwner ? { prompt = .rename(session) } : nil, reconnect: model.account.retryConnection,
                        showChanges: { model.sessions.showChanges(session) },
                    )
                }
            }
            .sharedBackgroundVisibility(.hidden)
            if let session {
                ToolbarItemGroup(placement: .topBarTrailing) {
                    if session.face != nil || chatting {
                        SessionFaceSwitch(face: face, identifier: "terminal.face")
                    }
                    let viewers = model.viewers(of: session)
                    if !viewers.isEmpty {
                        AvatarStack(people: viewers, size: 22, limit: 3)
                            .accessibilityElement(children: .combine)
                            .accessibilityLabel(Text("Here now: \(viewers.map(\.name).joined(separator: ", "))"))
                    }
                    if session.canvas != nil {
                        CanvasKey(session: session, canvas: model.sessions.canvas, identifier: "terminal.canvas") {
                            model.sessions.canvas.open(session)
                            canvasOpen = true
                        }
                    }
                    SessionMenu(session: session, prompt: $prompt, showsSharing: $showsSharing,
                                find: showsChat(for: session) && !session.showsChatProgress ? { finding = true } : nil,
                                interrupt: controller.interrupt)
                    {
                        openBrowser(of: session)
                    } openScreen: {
                        openScreen(of: session)
                    } addFile: {
                        addingFile = true
                    }
                }
                .sharedBackgroundVisibility(.hidden)
            }
        }
        .toolbarVisibility(.hidden, for: .tabBar)
        .modifier(CanvasFilePicker(isPresented: $addingFile, session: session) { canvasOpen = true })
        .onAppear {
            controller.appear(active: scenePhase == .active)
            followCanvas()
            ScreenAwake.sessionShown()
        }
        .onDisappear {
            controller.disappear()
            ScreenAwake.sessionGone()
        }
        .onChange(of: scenePhase) { _, phase in
            controller.setActive(phase == .active)
            followCanvas()
        }
        .onChange(of: model.lock.locked) { _, locked in
            controller.refresh()
            followCanvas()
            if !locked, !canvasOpen, keyboard.input(composing: false) == .composing {
                composing = true
            }
        }
        .onChange(of: session?.canvas?.open) { _, _ in followCanvas() }
        .onChange(of: session?.canvas?.change) { _, _ in followCanvas() }
        .onChange(of: session.map { model.sessions.canvas.watchingWindow($0) } ?? false) { _, watching in
            if watching { canvasOpen = true }
        }
        .onChange(of: canvasOpen) { _, open in
            if open {
                arrival = nil
            }
        }
        .task(id: arrival) {
            guard arrival != nil, !voiceOver else { return }
            try? await Task.sleep(for: CanvasBanner.stay)
            if !Task.isCancelled {
                arrival = nil
            }
        }
        .onChange(of: liveKey) { _, _ in controller.refresh() }
        .onChange(of: controller.sessionId) { _, _ in prompt = nil }
        .onChange(of: composing) { _, focused in
            if !focused {
                keyboard.composerClosed(locked: model.lock.locked)
            }
        }
        .onChange(of: session == nil || session?.hidden == true) { _, gone in
            if gone, controller.ending {
                dismiss()
            }
        }
        .onReceive(NotificationCenter.default.publisher(for: .GCKeyboardDidConnect)) { _ in keyboard.hardwareChanged(true) }
        .onReceive(NotificationCenter.default.publisher(for: .GCKeyboardDidDisconnect)) { _ in
            keyboard.hardwareChanged(GCKeyboard.coalesced != nil)
        }
        .sessionPrompts($prompt) { controller.noteEnding() }
        .sheet(isPresented: $showsSharing) {
            SessionSharingSheet(sessionId: controller.sessionId)
        }
        .fullScreenCover(isPresented: $canvasOpen) {
            CanvasScreen(sessionId: controller.sessionId)
        }
        .sensoryFeedback(.selection, trigger: controller.presses)
        .sensoryFeedback(.impact(flexibility: .solid), trigger: controller.sent)
        .sensoryFeedback(.warning, trigger: session?.needsUser == true) { old, new in !old && new }
    }

    private func open(_ id: String) {
        if model.sessions.session(id) != nil {
            openRoute(SessionRoute(sessionId: id))
        } else {
            model.notices.show(String(localized: "This session is not available."))
        }
    }

    private func followCanvas() {
        guard let session = controller.session else { return }
        let store = model.sessions.canvas
        for news in controller.canvasNews() {
            switch news {
            case let .shown(shown) where canvasOpen:
                store.reveal(shown, in: session)
            case .shown:
                arrival = news
            case .changed where !canvasOpen && !store.isShut(session.id):
                arrival = news
            case .changed:
                break
            }
        }
    }

    private func openCanvas(at shown: CanvasShown, in session: RuntimeSession) {
        model.sessions.canvas.open(shown, in: session)
        canvasOpen = true
    }

    private func dismissArrival(in session: RuntimeSession) {
        model.sessions.canvas.closeCanvas(session.id)
        arrival = nil
    }

    private func openBrowser(of session: RuntimeSession) {
        Task {
            do {
                try await model.sessions.canvas.openBrowser(of: session)
            } catch { model.notices.show(error) }
        }
        canvasOpen = true
    }

    private func openScreen(of session: RuntimeSession) {
        Task {
            do {
                try await model.sessions.canvas.openScreen(of: session)
            } catch { model.notices.show(error) }
        }
        canvasOpen = true
    }

    private func showsChat(for session: RuntimeSession) -> Bool {
        guard chatting else { return false }
        if session.isConnected {
            return true
        }
        return model.sessions.canvas.chat(session.id).loaded
            && !session.hostOffline
            && session.connectionState != .blocked
            && !session.unreachable(online: model.account.online)
            && controller.openFailure == nil
    }

    private func stage(_ session: RuntimeSession?) -> some View {
        let showingChat = session.map(showsChat(for:)) ?? false
        return stageContent(session)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .sessionTile(shown: !showingChat && !(session == nil && controller.ending))
            .overlay(alignment: .top) {
                VStack(spacing: 8) {
                    if waitsForConnection(session) {
                        ReconnectingNotice(identifier: "terminal.reconnecting")
                    }
                    if let note = controller.sizeNote, session?.isConnected == true, !chatting {
                        TerminalSizeNote(note: note, resize: controller.resizeHere)
                            .transition(.move(edge: .top).combined(with: .opacity))
                    }
                    if let arrival, let session, session.canvas?.shown(arrival.shown.key) != nil {
                        CanvasBanner(news: arrival) {
                            openCanvas(at: arrival.shown, in: session)
                        } dismiss: {
                            dismissArrival(in: session)
                        }
                        .transition(.move(edge: .top).combined(with: .opacity))
                    }
                }
                .padding(8)
                .animation(theme.motion.spring, value: waitsForConnection(session))
                .animation(theme.motion.soft, value: controller.sizeNote)
                .animation(theme.motion.spring, value: arrival)
            }
            .overlay(alignment: .bottomTrailing) {
                ZStack {
                    if let file = controller.file, let computer = session?.otherComputer {
                        FileNotice(name: file.name, computer: computer, fraction: file.fraction, arrived: file.arrived)
                            .padding(10)
                            .transition(.opacity.combined(with: .offset(y: 8)))
                            .allowsHitTesting(false)
                    }
                }
                .animation(theme.motion.spring, value: controller.file == nil)
            }
            .terminalScope(look(of: session))
    }

    private func look(of session: RuntimeSession?) -> TerminalLook {
        guard let session, !showsChat(for: session) else {
            return theme.isDark ? .dark : .light
        }
        return session.terminalLook
    }

    private func waitsForConnection(_ session: RuntimeSession?) -> Bool {
        guard let session else { return false }
        if showsChat(for: session), !session.isConnected {
            return true
        }
        return session.waitsForConnection && controller.renderState == .rendered
    }

    @ContentBuilder
    private func stageContent(_ session: RuntimeSession?) -> some View {
        if let session {
            let chat = model.sessions.canvas.chat(session.id)
            let showingChat = showsChat(for: session)
            let surface = session.isConnected && !chatting ? controller.surface : nil
            let cover = showingChat ? nil
                : SessionCover.of(session, unreachable: session.unreachable(online: model.account.online), opening: controller.opening,
                                  failure: controller.openFailure, power: session.hostDeviceId.flatMap { model.power.computers[$0] },
                                  render: surface.map { _ in controller.renderState })
            let showOnCanvas: (CanvasShown) -> Void = { openCanvas(at: $0, in: session) }
            ZStack {
                if showingChat, session.showsChatProgress {
                    ProgressCaption(text: session.startingChat == true ? String(localized: "Starting…") : session.statusLabel)
                } else if showingChat {
                    SessionChatView(chat: chat, agent: session.agent, me: model.sessions.userId,
                                    otherComputer: session.otherComputer, canvas: session.canvas, openCanvas: showOnCanvas,
                                    names: [session.name, session.projectName, session.folderName].compactMap(\.self),
                                    keys: chatKeys, canChangeModel: session.canControl && session.programLive != nil, openSession: open,
                                    goOn: session.offersContinue ? { model.sessions.continueTask(session) } : nil,
                                    finding: $finding)
                    {
                        model.sessions.pick(.terminal, of: session.id)
                    } modelKey: { name, effort, open in
                        ChatModelMenu(session: session, name: name, effort: effort, open: open)
                    }
                    .onChange(of: session.isConnected) { _, connected in
                        if connected {
                            chat.reopenIfNeeded()
                        }
                    }
                    .transition(.identity)
                }
                if let surface {
                    TerminalRowsFrame(renderer: surface.renderer) {
                        TerminalRendererView(
                            session: surface.renderer,
                            sessionName: session.name,
                            accessibilityIdentifier: "terminal.surface",
                            shouldFocus: keyboard.focusesTerminal(composing: composing) && controller.canType && keyboardAllowed,
                            allowsFocus: keyboardAllowed,
                            allowsInput: controller.canType,
                            asksBeforeClipboardRead: !session.isOwner,
                            otherComputer: session.otherComputer,
                            isSurfaceVisible: controller.presence.watching && controller.renderState == .rendered,
                            onFocusChange: { focused in
                                keyboard.terminalFocused(focused, allowed: keyboardAllowed)
                                if focused {
                                    controller.focusTerminal()
                                }
                            },
                            onTap: controller.tapped,
                        )
                    }
                    .onDisappear { keyboard.terminalGone() }
                    .padding(5)
                    .id(surface.token.subscriptionId)
                    .transition(.identity)
                }
                if let cover {
                    SessionCoverCard(cover: cover, connect: controller.open, reconnect: model.account.retryConnection, retry: controller.retry) {
                        if let host = session.hostDeviceId {
                            model.power.wake(host)
                        }
                    }
                    .clipShape(RoundedRectangle(cornerRadius: Radius.tile, style: .continuous))
                    .transition(.opacity)
                }
            }
            .animation(theme.motion.fade, value: cover)
        } else if !controller.ending {
            SessionEnded { dismiss() }
        }
    }
}

private struct ChatModelMenu: View {
    @Environment(AppModel.self) private var model
    let session: RuntimeSession
    let name: String
    let effort: String?
    @Binding var open: Bool

    private var face: ChatModelFace {
        var models: AgentModels?
        if session.isOwner, let host = session.hostDeviceId {
            models = model.launcher(for: host).models[session.agent.rawValue]
        }
        return ChatModelFace(models: models, model: name, effort: effort, opens: session.canControl && session.programLive != nil)
    }

    var body: some View {
        if session.canControl, let live = session.programLive {
            Button { open = true } label: { face }
                .buttonStyle(.factKey(open: open))
                .loadsAgentModels(of: session)
                .factSheet(Text("Model"), isPresented: $open, detents: [.medium, .large], identifier: "chat.model") {
                    Form {
                        AgentMenuSection(session: session, live: live)
                    }
                    .scrollContentBackground(.hidden)
                }
                .accessibilityLabel(Text("Model"))
                .accessibilityValue(Text(verbatim: face.title))
                .accessibilityIdentifier("terminal.chat.model")
        } else {
            face.factKey()
        }
    }
}
