import KodosiBridge
import KodosiLinks
import SwiftUI

/// Rows keep the name of the agent that wrote them after the agent ends; until the agent reports,
/// `agent` (the terminal's program) names them. Pass the signed-in user ID as `me` so messages
/// from other participants display their names. `modelKey` builds the control that changes the
/// agent's model and effort, which `/model` also opens. `showTerminal` shows the terminal's screen
/// in place of the chat. Links open by the same rules as links in the terminal, and
/// `otherComputer` names the computer of a session that is not on this device, where its files
/// are. A link to what the session's `canvas` shows opens there instead, with `openCanvas`, and so
/// does the name of a file that the canvas shows. `names`, such as the session's and its project's, help talking spell them right.
/// `goOn` lets an agent that a restart stopped in the middle of a task go on. `openSession` opens
/// the session of an agent that a message names. `keys` counts the times that a person picked the
/// session while its chat may take the keyboard: the message field takes the keyboard at each new
/// count, while the chat takes messages.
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
    let openSession: ((String) -> Void)?
    let goOn: (() -> Void)?
    let showTerminal: () -> Void
    let modelKey: (_ model: String, _ effort: String?, _ open: Binding<Bool>) -> ModelKey
    @FocusState private var focused: Bool
    @State private var sent = 0
    @State private var opened: ChatPictureOpening?
    /// The message field had the keyboard when a picture opened large, and gets it back once the
    /// picture closes.
    @State private var refocus = false

    public init(
        chat: SessionChat, agent: AgentKind, me: String?, otherComputer: String?, canvas: KodosiBridge.Canvas? = nil,
        openCanvas: ((CanvasShown) -> Void)? = nil, names: [String] = [], keys: Int? = nil,
        openSession: ((String) -> Void)? = nil, goOn: (() -> Void)? = nil,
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
        self.openSession = openSession
        self.goOn = goOn
        self.showTerminal = showTerminal
        self.modelKey = modelKey
    }

    public var body: some View {
        VStack(spacing: 0) {
            ChatThread(chat: chat, agent: chat.facts.agent.flatMap(AgentKind.init(rawValue:)) ?? agent, me: me, sent: sent)
            ChatDock(chat: chat, agent: agent, names: names, focused: $focused, modelKey: modelKey, goOn: goOn,
                     showTerminal: showTerminal)
            {
                sent += 1
            }
            .layoutPriority(1)
        }
        .background(theme.colors.chat)
        .takesPictures(chat)
        .environment(\.chatPictures, ChatPictureShow(chat: chat, open: openPicture))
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
                return .systemAction(target)
            }
            clicked.reviewInKeyWindow(from: .terminal)
            return .handled
        })
        .task { await chat.watch() }
        .onChange(of: chat.canWrite ? keys : nil, initial: true) { _, keys in
            guard keys != nil else { return }
            Task { focused = true }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("chat")
    }

    /// Opens a picture large. The viewer brings its own motion, so the presentation has none.
    private func openPicture(_ picture: ChatPicture) {
        guard opened == nil, !picture.name.isEmpty else { return }
        refocus = focused
        focused = false
        withTransaction(\.disablesAnimations, true) { opened = ChatPictureOpening(name: picture.name) }
    }

    private func closePicture() {
        withTransaction(\.disablesAnimations, true) { opened = nil }
        if refocus {
            // The field takes the keyboard once the window no longer lies under the viewer.
            Task { focused = true }
        }
    }
}

/// The two ways to bring the agent of another terminal into a chat.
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
        SegmentedPill(selection: $face, options: [
            SegmentOption(value: .terminal, title: String(localized: "Terminal", bundle: .module), symbol: .terminal),
            SegmentOption(value: .chat, title: String(localized: "Chat", bundle: .module), symbol: .message),
        ], compact: true, symbolic: true, identifier: identifier)
    }
}
