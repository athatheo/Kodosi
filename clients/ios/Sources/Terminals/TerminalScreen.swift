import GameController
import KodosiBridge
import KodosiDesign
import KodosiTerminal
import KodosiTerminalSessions
import SwiftUI

struct TerminalScreen: View {
    @Environment(AppModel.self) private var model
    let sessionId: String

    var body: some View {
        TerminalScreenContent(store: model.terminals, lock: model.lock, sessionId: sessionId)
            .id(sessionId)
    }
}

private struct TerminalLiveKey: Equatable {
    let connected: Bool
    let canControl: Bool
    let incarnation: String?
    let rendered: Bool
    let replacement: String?
}

private struct TerminalScreenContent: View {
    @Environment(AppModel.self) private var model
    @Environment(\.theme) private var theme
    @Environment(\.scenePhase) private var scenePhase
    @Environment(\.dismiss) private var dismiss
    @Environment(\.openRoute) private var openRoute
    @Environment(\.verticalSizeClass) private var verticalSizeClass
    @Environment(\.accessibilityVoiceOverEnabled) private var voiceOver
    @State private var controller: TerminalController
    @State private var prompt: TerminalPrompt?
    @State private var showsSharing = false
    @State private var canvasOpen = false
    @State private var arrival: CanvasNews?
    @State private var addingFile = false
    @State private var keyboard = TerminalKeyboard(hardware: GCKeyboard.coalesced != nil)
    @FocusState private var composing: Bool

    init(store: TerminalStore, lock: AppLock, sessionId: String) {
        _controller = State(initialValue: TerminalController(sessionId: sessionId, store: store, lock: lock))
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

    /// The chat takes the keyboard where the terminal takes it by itself: with a hardware keyboard,
    /// so that no keyboard comes up on the screen.
    private var chatKeys: Int? {
        keyboard.focusesTerminal(composing: composing) && keyboardAllowed ? 0 : nil
    }

    private var face: Binding<TerminalFace> {
        Binding {
            chatting ? .chat : .terminal
        } set: { face in
            model.terminals.pick(face, of: controller.sessionId)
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
            if let session, !chatting {
                TerminalControls(
                    controller: controller, session: session, input: input, compact: compact, composing: $composing,
                    actions: inputActions, goOn: { model.terminals.continueTask(session) },
                    menu: input.showsHeader(compact: compact)
                        ? nil
                        : TerminalMenu(session: session, prompt: $prompt, showsSharing: $showsSharing, capped: true,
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
                    TerminalTitle(
                        session: session, sign: model.terminals.sign(of: session), unreachable: model.unreachable(session),
                        rename: session.isOwner ? { prompt = .rename(session) } : nil, reconnect: model.account.retryConnection,
                        showChanges: { model.terminals.showChanges(session) },
                    )
                }
            }
            .sharedBackgroundVisibility(.hidden)
            if let session {
                ToolbarItemGroup(placement: .topBarTrailing) {
                    if session.face != nil || chatting {
                        TerminalFaceSwitch(face: face, identifier: "terminal.face")
                    }
                    let viewers = model.viewers(of: session)
                    if !viewers.isEmpty {
                        AvatarStack(people: viewers, size: 22, limit: 3)
                            .accessibilityElement(children: .combine)
                            .accessibilityLabel(Text("Here now: \(viewers.map(\.name).joined(separator: ", "))"))
                    }
                    if session.canvas != nil {
                        CanvasKey(session: session, canvas: model.terminals.canvas) {
                            model.terminals.canvas.open(session)
                            canvasOpen = true
                        }
                    }
                    TerminalMenu(session: session, prompt: $prompt, showsSharing: $showsSharing, interrupt: controller.interrupt) {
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
        .toolbar(.hidden, for: .tabBar)
        .modifier(CanvasFilePicker(isPresented: $addingFile, session: session) { canvasOpen = true })
        .onAppear {
            controller.appear(active: scenePhase == .active)
            followCanvas()
            ScreenAwake.terminalShown()
        }
        .onDisappear {
            controller.disappear()
            ScreenAwake.terminalGone()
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
        .terminalPrompts($prompt) { controller.noteEnding() }
        .sheet(isPresented: $showsSharing) {
            TerminalSharingSheet(sessionId: controller.sessionId)
        }
        .fullScreenCover(isPresented: $canvasOpen) {
            CanvasScreen(sessionId: controller.sessionId)
        }
        .sensoryFeedback(.selection, trigger: controller.presses)
        .sensoryFeedback(.impact(flexibility: .solid), trigger: controller.sent)
        .sensoryFeedback(.warning, trigger: session?.needsUser == true) { old, new in !old && new }
    }

    /// Opens the terminal of an agent that a message of the chat names.
    private func open(_ terminal: String) {
        if model.terminals.session(terminal) != nil {
            openRoute(TerminalRoute(sessionId: terminal))
        } else {
            model.notices.show(String(localized: "This terminal is not available."))
        }
    }

    private func followCanvas() {
        guard let session = controller.session else { return }
        let store = model.terminals.canvas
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
        model.terminals.canvas.open(shown, in: session)
        canvasOpen = true
    }

    private func dismissArrival(in session: RuntimeSession) {
        model.terminals.canvas.closeCanvas(session.id)
        arrival = nil
    }

    private func openBrowser(of session: RuntimeSession) {
        Task {
            do {
                try await model.terminals.canvas.openBrowser(of: session)
            } catch { model.notices.show(error) }
        }
        canvasOpen = true
    }

    private func openScreen(of session: RuntimeSession) {
        Task {
            do {
                try await model.terminals.canvas.openScreen(of: session)
            } catch { model.notices.show(error) }
        }
        canvasOpen = true
    }

    private func stage(_ session: RuntimeSession?) -> some View {
        stageContent(session)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .terminalTile(shown: !(chatting && session?.isConnected == true))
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
            }
            .overlay(alignment: .bottomTrailing) {
                if let picture = controller.picture, let computer = session?.otherComputer {
                    PictureNotice(computer: computer, fraction: picture.fraction, arrived: picture.arrived)
                        .padding(10)
                        .transition(.opacity.combined(with: .offset(y: 8)))
                        .allowsHitTesting(false)
                }
            }
            .terminalScope(look(of: session))
            .animation(theme.motion.soft, value: liveKey)
            .animation(theme.motion.spring, value: waitsForConnection(session))
            .animation(theme.motion.soft, value: controller.sizeNote)
            .animation(theme.motion.spring, value: controller.picture == nil)
            .animation(theme.motion.spring, value: arrival)
    }

    /// Full-screen chat follows the app theme instead of the terminal's light/dark look.
    private func look(of session: RuntimeSession?) -> TerminalLook {
        guard let session, !(chatting && session.isConnected) else { return theme.isDark ? .dark : .light }
        return session.terminalLook
    }

    private func waitsForConnection(_ session: RuntimeSession?) -> Bool {
        session?.waitsForConnection == true && controller.renderState == .rendered
    }

    @ContentBuilder
    private func stageContent(_ session: RuntimeSession?) -> some View {
        if let session {
            let surface = session.isConnected && !chatting ? controller.surface : nil
            let cover = chatting && session.isConnected ? nil
                : TerminalCover.of(session, unreachable: model.unreachable(session), opening: controller.opening,
                                   failure: controller.openFailure, power: session.hostDeviceId.flatMap { model.power.computers[$0] },
                                   render: surface.map { _ in controller.renderState })
            let showOnCanvas: (CanvasShown) -> Void = { openCanvas(at: $0, in: session) }
            ZStack {
                if chatting, session.isConnected {
                    TerminalChatView(chat: model.terminals.canvas.chat(session.id), agent: session.agent, me: model.terminals.userId,
                                     otherComputer: session.otherComputer, canvas: session.canvas, openCanvas: showOnCanvas,
                                     names: [session.name, session.projectName, session.folderName].compactMap(\.self),
                                     keys: chatKeys, openTerminal: open,
                                     goOn: session.offersContinue ? { model.terminals.continueTask(session) } : nil)
                    {
                        model.terminals.pick(.terminal, of: session.id)
                    } modelKey: { name, effort, open in
                        ChatModelMenu(session: session, name: name, effort: effort, open: open)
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
                    TerminalCoverCard(cover: cover, connect: controller.open, reconnect: model.account.retryConnection, retry: controller.retry) {
                        if let host = session.hostDeviceId {
                            model.power.wake(host)
                        }
                    }
                    .clipShape(RoundedRectangle(cornerRadius: Radius.tile, style: .continuous))
                    .transition(.opacity)
                }
            }
            .animation(theme.motion.fade, value: cover)
        } else {
            TerminalEnded { dismiss() }
        }
    }
}

/// The model shown in a chat's facts opens a sheet with the agent's model, effort, and fast mode;
/// `/model` opens the same sheet.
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
            Button { open = true } label: {
                face.padding(.horizontal, -3)
            }
            .buttonStyle(.kodosi(open ? .tinted : .secondary, size: .small))
            .loadsAgentModels(of: session)
            .sheet(isPresented: $open) {
                NavigationStack {
                    Form {
                        AgentMenuSection(session: session, live: live)
                    }
                    .toolbar {
                        ToolbarItem(placement: .confirmationAction) {
                            Button("Done") { open = false }
                        }
                    }
                }
                .presentationDetents([.medium, .large])
            }
            .accessibilityLabel(Text("Model"))
            .accessibilityValue(Text(verbatim: face.title))
            .accessibilityIdentifier("terminal.chat.model")
        } else {
            face.padding(.horizontal, 4)
        }
    }
}
