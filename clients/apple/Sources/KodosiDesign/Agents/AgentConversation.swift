import Foundation
import KodosiBridge
import SwiftUI

extension EnvironmentValues {
    @Entry var proseFolder: String?
    @Entry var proseShown: [String] = []
    @Entry var measuresProseBlocks = false
    @Entry var messageMenu = false
    @Entry var messageBox: any MessageBox?
    @Entry public var messageWords: MessageWords?
}

/// The message box beside a conversation, which also takes words from its messages.
@MainActor
protocol MessageBox: AnyObject {
    /// The conversation that the box writes to, while it takes words.
    var conversation: String? { get }
    func add(_ words: String)
    func cite(_ words: String)
}

extension MessageBox {
    var messageDraft: MessageDraft? {
        conversation.map { MessageDraft(box: self, id: $0) }
    }
}

/// The box of one conversation. Words that a person chose there never reach another one that opened meanwhile.
@MainActor
struct MessageDraft: Identifiable {
    fileprivate let box: any MessageBox
    let id: String

    func write(_ words: String) {
        if box.conversation == id { box.add(words) }
    }

    func quote(_ words: String) {
        if !words.isEmpty, box.conversation == id { box.cite(words) }
    }
}

extension SessionChat: MessageBox {
    var conversation: String? { canWriteMessage ? destination : nil }

    func add(_ words: String) {
        write(words)
    }

    func cite(_ words: String) {
        quote = words
        drafted += 1
    }
}

extension DosiStore: MessageBox {
    var conversation: String? { snapshot?.conversation?.id ?? "" }

    func add(_ words: String) {
        ask(about: words)
    }

    func cite(_ words: String) {
        ask(about: words.quoted + "\n\n")
    }
}

/// The words of a message that a person looks at to copy or quote some of them.
@MainActor
@Observable
public final class MessageWords {
    fileprivate struct Shown: Identifiable {
        let id = UUID()
        let text: String
        /// How the message opens its links. It can be from another computer.
        let links: OpenURLAction
        let draft: MessageDraft?
    }

    fileprivate var shown: Shown?

    public func show(_ text: String, links: OpenURLAction) {
        show(text, links: links, for: nil)
    }

    fileprivate func show(_ text: String, links: OpenURLAction, for draft: MessageDraft?) {
        shown = Shown(text: text, links: links, draft: draft)
    }
}

/// Their sheet belongs to the page: a row goes away when the conversation moves on, and would take the sheet with it.
private struct ShowsMessageWords: ViewModifier {
    @Environment(\.messageBox) private var box
    @State private var words = MessageWords()

    func body(content: Content) -> some View {
        content
            .environment(\.messageWords, words)
            .sheet(item: $words.shown) { shown in
                let draft = shown.draft?.id == box?.conversation ? shown.draft : nil
                SelectableTextSheet(text: shown.text, quote: draft?.quote).environment(\.openURL, shown.links)
            }
    }
}

extension View {
    func messageTextSelection() -> some View {
        modifier(MessageTextSelection())
    }
}

public extension View {
    /// On a page with messages, inside of its message box.
    func showsMessageWords() -> some View {
        modifier(ShowsMessageWords())
    }

    /// What a person can do with the text of a message. `find` looks for words in the whole conversation.
    func copiesMessage(
        _ text: String?, beside: Bool = false, find: (() -> Void)? = nil, report: ReportTarget? = nil,
        preview: some Shape = RoundedRectangle(cornerRadius: Radius.md, style: .continuous),
    ) -> some View {
        modifier(MessageCopy(text: text, beside: beside, find: find, report: report, preview: AnyShape(preview)))
    }
}

private struct MessageTextSelection: ViewModifier {
    @Environment(\.messageMenu) private var messageMenu

    func body(content: Content) -> some View {
        if messageMenu {
            content
        } else {
            content.textSelection(.enabled)
        }
    }
}

private struct MessageCopy: ViewModifier {
    @Environment(\.theme) private var theme
    @Environment(\.messageBox) private var box
    @Environment(\.messageWords) private var words
    @Environment(\.openURL) private var openURL
    let text: String?
    let beside: Bool
    let find: (() -> Void)?
    @Environment(\.reportContent) private var reportContent
    let report: ReportTarget?
    let preview: AnyShape
    #if os(macOS)
        @State private var hovered = false
        private static let room: CGFloat = 28
    #endif

    func body(content: Content) -> some View {
        face(content)
            .contextMenu {
                if let text { menu(text) }
            }
            .accessibilityActions {
                if let text {
                    key("Copy", .copy) { Pasteboard.copy(text) }
                    if let report { key("Report…", .flag) { reportContent(report, text) } }
                }
            }
    }

    @ContentBuilder private func face(_ content: Content) -> some View {
        #if os(macOS)
            if beside, let text {
                content
                    .padding(.leading, Self.room)
                    .contentShape(Rectangle())
                    .overlay(alignment: .bottomLeading) {
                        CopyKey(text: text, identifier: "chat.message.copy", size: 22)
                            .padding(.bottom, 5)
                            .opacity(hovered ? 1 : 0)
                            .allowsHitTesting(hovered)
                            .accessibilityHidden(true)
                    }
                    .onHover { hovered = $0 }
                    .padding(.leading, -Self.room)
                    .animation(theme.motion.hover, value: hovered)
            } else {
                content
            }
        #else
            content.environment(\.messageMenu, true).contentShape(.contextMenuPreview, preview)
        #endif
    }

    @ContentBuilder private func menu(_ text: String) -> some View {
        let draft = box?.messageDraft
        key("Copy", .copy) { Pasteboard.copy(text) }
        #if os(macOS)
            if draft != nil {
                key("Quote selection", .quote) { words?.show(text, links: openURL, for: draft) }
            }
        #else
            key("Select text", .focus) { words?.show(text, links: openURL, for: draft) }
        #endif
        if let draft {
            key("Add to draft", .textAppend) { draft.write(text) }
        }
        Divider()
        if MessageReader.shared.reading == text {
            key("Stop reading", .stop.fill) { MessageReader.shared.stop() }
        } else {
            key("Read aloud", .speaker) { MessageReader.shared.read(text) }
        }
        if let find {
            Divider()
            key("Find in chat", .search, action: find)
        }
        if let report {
            Divider()
            key("Report…", .flag) { reportContent(report, text) }
        }
    }

    private func key(_ title: LocalizedStringKey, _ icon: KodosiIcon, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            #if os(macOS)
                Text(title, bundle: .module)
            #else
                Label { Text(title, bundle: .module) } icon: { Image(icon: icon) }
            #endif
        }
    }
}

struct MessageKeys: View {
    @Environment(\.messageBox) private var box
    @Environment(\.messageWords) private var words
    @Environment(\.openURL) private var openURL
    let text: String
    let row: String
    var scope = "chat"
    #if os(iOS)
        private static let size: CGFloat = 30
    #else
        private static let size: CGFloat = 24
    #endif

    var body: some View {
        HStack(spacing: 2) {
            CopyKey(text: text, identifier: "\(scope).message.copy.\(row)", size: Self.size)
            if let draft = box?.messageDraft {
                IconButton(title: "Quote selection", bundle: .module, symbol: .quote, identifier: "\(scope).message.quote.\(row)", size: Self.size) {
                    words?.show(text, links: openURL, for: draft)
                }
            }
            let reading = MessageReader.shared.reading == text
            IconButton(
                title: reading ? "Stop reading" : "Read aloud", bundle: .module, symbol: reading ? .stop.fill : .speaker,
                identifier: "\(scope).message.read.\(row)", size: Self.size, active: reading,
            ) {
                if reading {
                    MessageReader.shared.stop()
                } else {
                    MessageReader.shared.read(text)
                }
            }
        }
        .padding(.leading, -Self.size * 0.28)
    }
}

/// Keeps the end of a conversation in view while the person reads there. When they scroll up, it leaves their place alone
/// until they come back to the end.
private struct FollowsEnd: ViewModifier {
    @Environment(\.onScreen) private var onScreen
    @Environment(\.scenePhase) private var scenePhase
    @Binding var following: Bool
    @Binding var position: ScrollPosition
    @Binding var holding: Bool
    let atEnd: Binding<Bool>?
    @State private var phase = ScrollPhase.idle
    @State private var snapScheduled = false
    @State private var endUpdate = EndUpdate()
    @State private var place = PagePlace()

    /// When a part above gets another height, the page is higher at once and moves along one step later. In between its end seems
    /// far away, and the key "Latest" would come and go. Publish only where the page comes to rest.
    @MainActor
    private final class EndUpdate {
        private var pending: Bool?

        func set(_ value: Bool, on binding: Binding<Bool>) {
            if pending != nil {
                pending = value
                return
            }
            guard value != binding.wrappedValue else { return }
            pending = value
            Task { @MainActor [weak self] in
                guard let self, let pending else { return }
                self.pending = nil
                if binding.wrappedValue != pending { binding.wrappedValue = pending }
            }
        }
    }

    func body(content: Content) -> some View {
        content
            .environment(\.pagePlace, place)
            .scrollPosition($position)
            .defaultScrollAnchor(following ? .bottomLeading : nil, for: .initialOffset)
            .defaultScrollAnchor(following && !holding ? .bottomLeading : nil, for: .sizeChanges)
            .onChange(of: onScreen) { _, shown in
                if shown { scheduleSnap() }
            }
            .onChange(of: scenePhase) { _, phase in
                if phase == .active, onScreen { scheduleSnap() }
            }
        #if os(macOS)
            .onGeometryChange(for: CGFloat.self, of: { $0.size.height }) { before, height in
                if height < before { scheduleSnap() }
            }
        #endif
            .onScrollGeometryChange(for: ScrollGeometry.self) { $0 } action: { old, new in
                // How far somebody scrolled. The page also moves itself, and knows its place then.
                var movedUp: CGFloat = 0
                if new.top != old.top {
                    movedUp = place.top - new.top
                    place.top = new.top
                }
                if let atEnd { endUpdate.set(new.showsEnd, on: atEnd) }
                // Who saw the end goes on to see it in a smaller page, also after a step opened and held the page.
                if new.fits || (new.room < old.room && old.showsEnd) {
                    if !following, !holding {
                        following = true
                        scheduleSnap()
                    }
                    if new.fits { return }
                }
                let sizeChanged = new.contentSize != old.contentSize
                    || new.containerSize != old.containerSize
                    || new.contentInsets != old.contentInsets
                let userScrolling = phase == .tracking || phase == .interacting || phase == .decelerating
                let reading = userScrolling || (!sizeChanged && position.isPositionedByUser)
                if reading, movedUp > Self.leaves(phase) {
                    if following {
                        following = false
                    }
                } else if sizeChanged || (following && !reading) {
                    if following, !holding, phase == .idle, abs(new.top - new.end) > 0.5 {
                        scheduleSnap()
                    }
                } else if new.showsEnd, movedUp < -0.5,
                          !holding || phase == .interacting || phase == .decelerating
                {
                    if !following {
                        following = true
                    }
                }
            }
            .onScrollPhaseChange { _, new in phase = new }
    }

    private func scheduleSnap() {
        guard !snapScheduled else { return }
        snapScheduled = true
        Task { @MainActor in
            snapScheduled = false
            guard following, !holding, phase == .idle else { return }
            withTransaction(\.disablesAnimations, true) {
                position.scrollTo(edge: .bottom)
            }
        }
    }

    private static func leaves(_ phase: ScrollPhase) -> CGFloat {
        switch phase {
        case .tracking, .interacting, .decelerating:
            0.5
        case .animating, .idle:
            #if os(iOS)
                .infinity
            #else
                8
            #endif
        }
    }
}

private extension ScrollGeometry {
    /// The height in which the page shows.
    var room: CGFloat { max(0, containerSize.height - contentInsets.top - contentInsets.bottom) }
    var top: CGFloat { contentOffset.y + contentInsets.top }
    /// The top of a page that stands at its end.
    var end: CGFloat { max(0, contentSize.height - room) }
    var fits: Bool { room > 0 && contentSize.height <= room }
    var showsEnd: Bool { fits || top >= end - 40 }
}

public extension View {
    func followsEnd(
        _ following: Binding<Bool>, position: Binding<ScrollPosition>, holding: Binding<Bool> = .constant(false),
        atEnd: Binding<Bool>? = nil,
    ) -> some View {
        modifier(FollowsEnd(following: following, position: position, holding: holding, atEnd: atEnd))
    }
}

public struct LatestKey: View {
    let unread: Int
    let action: () -> Void

    public init(unread: Int = 0, action: @escaping () -> Void) {
        self.unread = unread
        self.action = action
    }

    public var body: some View {
        Button(action: action) {
            Label {
                unread > 0 ? Text("\(unread) new", bundle: .module) : Text("Latest", bundle: .module)
            } icon: {
                Image(icon: .arrowDown)
            }
        }
        .buttonStyle(.kodosi(unread > 0 ? .primary : .secondary, size: .small)).padding(8)
        .transition(.move(edge: .bottom).combined(with: .opacity))
    }
}

public struct EarlierKey: View {
    let loading: Bool
    let identifier: String
    let action: () -> Void

    public init(loading: Bool, identifier: String, action: @escaping () -> Void) {
        self.loading = loading
        self.identifier = identifier
        self.action = action
    }

    public var body: some View {
        Button(action: action) {
            Label {
                loading ? Text("Loading…", bundle: .module) : Text("Earlier messages", bundle: .module)
            } icon: {
                Image(icon: .arrowUp)
            }
        }
        .buttonStyle(.kodosi(.ghost, size: .small))
        .frame(maxWidth: .infinity)
        .disabled(loading)
        .accessibilityIdentifier(identifier)
    }
}

private extension String {
    /// The words as a quote in a message.
    var quoted: String {
        components(separatedBy: .newlines).map { "> " + $0 }.joined(separator: "\n")
    }
}
