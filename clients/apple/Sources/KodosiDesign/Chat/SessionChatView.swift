import KodosiBridge
import KodosiLinks
import SwiftUI

public struct SessionChatView<ModelKey: View>: View {
    @Environment(\.theme) private var theme
    let chat: SessionChat
    let agent: AgentKind
    let me: String?
    let otherComputer: String?
    let canvas: KodosiBridge.Canvas?
    let openCanvas: ((CanvasShown) -> Void)?
    let names: [String]
    let keys: Int?
    let canChangeModel: Bool
    let openSession: ((String) -> Void)?
    let goOn: (() -> Void)?
    let showTerminal: () -> Void
    let modelKey: (_ model: String, _ effort: String?, _ open: Binding<Bool>) -> ModelKey
    let findingBinding: Binding<Bool>?
    #if os(macOS)
        @Environment(\.chatTakesKeys) private var takesKeys
        @State private var focused = false
        @State private var focusRequest = ComposerTextField.FocusRequest()
    #else
        @FocusState private var focused: Bool
    #endif
    @State private var wantsNextTurn = false
    @State private var opened: ChatPictureOpening?
    @State private var refocus = false
    @State private var localFinding = false

    private var finding: Binding<Bool> {
        findingBinding ?? $localFinding
    }

    public init(
        chat: SessionChat, agent: AgentKind, me: String?, otherComputer: String?, canvas: KodosiBridge.Canvas? = nil,
        openCanvas: ((CanvasShown) -> Void)? = nil, names: [String] = [], keys: Int? = nil,
        canChangeModel: Bool, openSession: ((String) -> Void)? = nil, goOn: (() -> Void)? = nil,
        finding: Binding<Bool>? = nil,
        showTerminal: @escaping () -> Void,
        @ContentBuilder modelKey: @escaping (_ model: String, _ effort: String?, _ open: Binding<Bool>) -> ModelKey,
    ) {
        self.chat = chat
        self.agent = agent
        self.me = me
        self.otherComputer = otherComputer
        self.canvas = canvas
        self.openCanvas = openCanvas
        self.names = names
        self.keys = keys
        self.canChangeModel = canChangeModel
        self.openSession = openSession
        self.goOn = goOn
        findingBinding = finding
        self.showTerminal = showTerminal
        self.modelKey = modelKey
    }

    public var body: some View {
        VStack(spacing: 0) {
            ChatThread(chat: chat, agent: chat.facts.agent.flatMap(AgentKind.init(rawValue:)) ?? agent, me: me,
                       wantsNextTurn: $wantsNextTurn, finding: finding)
                .id(chat.destination)
            #if os(macOS)
                ChatDock(chat: chat, agent: agent, names: names, canChangeModel: canChangeModel, focused: $focused, focusRequest: $focusRequest,
                         modelKey: modelKey, goOn: goOn, showTerminal: showTerminal, find: { finding.wrappedValue.toggle() })
                {
                    if !chat.working, chat.queued.isEmpty {
                        wantsNextTurn = true
                    }
                }
                .layoutPriority(1)
            #else
                ChatDock(chat: chat, agent: agent, names: names, canChangeModel: canChangeModel, focused: $focused, modelKey: modelKey, goOn: goOn,
                         showTerminal: showTerminal, find: { finding.wrappedValue.toggle() })
                {
                    if !chat.working, chat.queued.isEmpty {
                        wantsNextTurn = true
                    }
                }
                .layoutPriority(1)
            #endif
        }
        .background(theme.colors.chat)
        .takesFiles(chat.attachments, enabled: chat.canWrite)
        .environment(\.chatPictures, ChatPictureShow(chat: chat, open: openPicture))
        .environment(\.chatCanvas, ChatCanvas(canvas: canvas, open: openCanvas))
        .environment(\.chatDraft, chat)
        .environment(\.chatSessionOpener, openSession.map(ChatSessionOpener.init(open:)))
        .showsPictures(of: chat, opened: $opened, close: closePicture)
        .environment(\.proseFolder, chat.facts.folder)
        .environment(\.proseShown, openCanvas == nil ? [] : canvas?.items.map(\.key) ?? [])
        .environment(\.openURL, OpenURLAction { url in
            if let session = ProjectMentions.terminalId(in: url) {
                openSession?(session)
                return .handled
            }
            let link = url.written
            if let openCanvas, let shown = canvas?.opened(by: link) {
                openCanvas(shown)
                return .handled
            }
            let clicked = ClickedLink(link, otherComputer: otherComputer)
            if case let .open(target) = clicked.decision {
                #if os(macOS)
                    if ExternalOpen.openIfIsolated(target) {
                        return .handled
                    }
                #endif
                return .systemAction(target)
            }
            clicked.reviewInKeyWindow(from: .terminal)
            return .handled
        })
        .task(id: ObjectIdentifier(chat)) { await chat.watch() }
        .onChange(of: chat.destination) { previous, _ in
            guard !previous.isEmpty else { return }
            finding.wrappedValue = false
            wantsNextTurn = false
            if opened != nil {
                refocus = false
                closePicture()
            }
        }
        .task(id: chat.canWrite ? keys : nil) {
            guard keys != nil, chat.canWrite, !finding.wrappedValue, opened == nil, !Task.isCancelled else { return }
            #if os(macOS)
                if takesKeys { focusRequest.request(true) }
            #else
                focused = true
            #endif
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("chat")
    }

    private func openPicture(_ picture: ChatPicture) {
        guard opened == nil, !picture.name.isEmpty else { return }
        refocus = focused
        #if os(macOS)
            focusRequest.request(false)
        #else
            focused = false
        #endif
        withTransaction(\.disablesAnimations, true) { opened = ChatPictureOpening(name: picture.name) }
    }

    private func closePicture() {
        withTransaction(\.disablesAnimations, true) { opened = nil }
        if refocus, chat.canCompose, !finding.wrappedValue {
            refocus = false
            #if os(macOS)
                if takesKeys { focusRequest.request(true) }
            #else
                focused = true
            #endif
        }
    }
}

public enum ChatSymbol {
    public static let mention = KodosiIcon.at
    public static let handOff = KodosiIcon.turn
}

public struct SessionFaceSwitch: View {
    @Binding var face: SessionFace
    let identifier: String

    public init(face: Binding<SessionFace>, identifier: String) {
        _face = face
        self.identifier = identifier
    }

    public var body: some View {
        SegmentedPill(
            selection: $face, options: [SessionFace.terminal, .chat].map { SegmentOption(value: $0, title: $0.label, symbol: $0.symbol) },
            compact: true, symbolic: true, identifier: identifier,
        )
    }
}
