import KodosiBridge
import SwiftUI

public struct ProjectPostRecovery: View {
    @Environment(\.theme) private var theme
    let state: ProjectViewState

    public init(state: ProjectViewState) {
        self.state = state
    }

    public var body: some View {
        if let post = state.returnedPost {
            VStack(alignment: .leading, spacing: 4) {
                Text(verbatim: post.text).appTextStyle(.body).foregroundStyle(theme.colors.ink)
                    .lineLimit(2).copiesMessage(post.text)
                HStack(spacing: 6) {
                    Image(icon: .warning).foregroundStyle(theme.colors.caution)
                    Text(verbatim: post.reason).appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted).lineLimit(3)
                        .frame(maxWidth: .infinity, alignment: .leading)
                    Button {
                        state.message = state.message.isEmpty ? post.text : post.text + "\n" + state.message
                        state.returnedPost = nil
                    } label: { Text("Add to draft", bundle: .module) }
                        .buttonStyle(.kodosi(.tinted, size: .small))
                        .accessibilityIdentifier("project.message.restore")
                    IconButton(title: "Remove", bundle: .module, symbol: .close, identifier: "project.message.remove", size: 22) {
                        state.returnedPost = nil
                    }
                }
            }
            .padding(8)
            .raised(Radius.md, fill: theme.colors.raised)
        }
    }
}

public struct ProjectMentionCompletion: Equatable {
    private var dismissed: String?
    public private(set) var highlighted = 0

    public init() {}

    static func caret(in text: String, selection: TextSelection?) -> String.Index? {
        guard let selection else { return text.endIndex }
        guard case let .selection(range) = selection.indices, range.isEmpty else { return nil }
        return safeIndex(range.lowerBound, in: text)
    }

    static func bounds(in text: String, selection: TextSelection?) -> Range<String.Index> {
        guard let selection,
              case let .selection(range) = selection.indices,
              let lower = safeIndex(range.lowerBound, in: text),
              let upper = safeIndex(range.upperBound, in: text),
              lower <= upper
        else { return text.endIndex ..< text.endIndex }
        return lower ..< upper
    }

    static func safeIndex(_ index: String.Index, in text: String) -> String.Index? {
        guard !text.isEmpty else { return index == text.startIndex ? text.startIndex : nil }
        var utf8 = text
        utf8.makeContiguousUTF8()
        guard index >= utf8.startIndex, index <= utf8.endIndex else { return nil }
        let utf16Cap = utf8.utf8.index(utf8.startIndex, offsetBy: utf8.utf16.count)
        if index > utf16Cap, String(describing: index).contains("utf16") {
            return nil
        }
        guard let pos = index.samePosition(in: utf8) else { return nil }
        let byteOffset = utf8.utf8.distance(from: utf8.startIndex, to: pos)
        guard byteOffset <= text.utf8.count else { return nil }
        let target = text.utf8.index(text.startIndex, offsetBy: byteOffset)
        return String.Index(target, within: text)
    }

    public func query(in draft: String, focused: Bool) -> String? {
        query(in: draft, upTo: draft.endIndex, focused: focused)
    }

    public func query(in draft: String, upTo caret: String.Index?, focused: Bool) -> String? {
        guard focused, let caret, let query = ProjectMentions.query(in: draft, upTo: caret), query != dismissed else { return nil }
        return query
    }

    public func query(in draft: String, utf16Caret: Int?, focused: Bool) -> String? {
        guard focused, let query = ProjectMentions.query(in: draft, utf16Caret: utf16Caret), query != dismissed else { return nil }
        return query
    }

    public func suggestions(in draft: String, focused: Bool, targets: [ProjectMention]) -> [ProjectMention] {
        query(in: draft, focused: focused).map { ProjectMentions.suggestions(for: $0, in: targets) } ?? []
    }

    public func suggestions(for query: String?, targets: [ProjectMention]) -> [ProjectMention] {
        query.map { ProjectMentions.suggestions(for: $0, in: targets) } ?? []
    }

    public func current(in suggestions: [ProjectMention]) -> ProjectMention? {
        suggestions.isEmpty ? nil : suggestions[min(highlighted, suggestions.count - 1)]
    }

    public mutating func start(in draft: inout String) {
        dismissed = nil
        draft = ProjectMentions.start(draft)
    }

    public mutating func pick(_ target: ProjectMention, in draft: inout String) {
        draft = ProjectMentions.complete(draft, with: target)
        highlighted = 0
    }

    public mutating func submit(_ draft: inout String, suggestions: [ProjectMention]) -> Bool {
        guard let target = current(in: suggestions) else { return true }
        pick(target, in: &draft)
        return false
    }

    public mutating func sent() {
        dismissed = nil
        highlighted = 0
    }

    public mutating func move(by offset: Int, in suggestions: [ProjectMention]) -> Bool {
        guard !suggestions.isEmpty else { return false }
        let count = suggestions.count
        highlighted = (min(highlighted, count - 1) + offset + count) % count
        return true
    }

    public mutating func dismiss(in draft: String, focused: Bool) -> Bool {
        dismiss(query: query(in: draft, focused: focused))
    }

    public mutating func dismiss(query: String?) -> Bool {
        guard let query else { return false }
        dismissed = query
        return true
    }

    public mutating func queryChanged() {
        highlighted = 0
    }
}

public extension View {
    func projectComposerKeys(
        _ completion: Binding<ProjectMentionCompletion>, state: ProjectViewState, focused: Bool, suggestions: [ProjectMention],
        send: @escaping () -> Void,
    ) -> some View {
        onKeyPress(.return, phases: .down) { press in
            guard press.modifiers.isDisjoint(with: [.shift, .option]) else { return .ignored }
            if completion.wrappedValue.submit(&state.message, suggestions: suggestions), state.canPost {
                send()
            }
            return .handled
        }
        .onKeyPress(.downArrow) { completion.wrappedValue.move(by: 1, in: suggestions) ? .handled : .ignored }
        .onKeyPress(.upArrow) { completion.wrappedValue.move(by: -1, in: suggestions) ? .handled : .ignored }
        .onKeyPress(.tab) {
            guard let target = completion.wrappedValue.current(in: suggestions) else { return .ignored }
            completion.wrappedValue.pick(target, in: &state.message)
            return .handled
        }
        .onKeyPress(.escape) {
            completion.wrappedValue.dismiss(in: state.message, focused: focused) ? .handled : .ignored
        }
        .onChange(of: completion.wrappedValue.query(in: state.message, focused: focused)) {
            completion.wrappedValue.queryChanged()
        }
    }
}

public struct ProjectMentionSuggestions: View {
    #if os(iOS)
        private static let face: CGFloat = 26
        private static let spacing: CGFloat = 10
        private static let inset: CGFloat = 10
        private static let height: CGFloat = 44
        private static let returnGlyph: CGFloat = 10
    #else
        private static let face: CGFloat = 22
        private static let spacing: CGFloat = 9
        private static let inset: CGFloat = 8
        private static let height: CGFloat = 32
        private static let returnGlyph: CGFloat = 9
    #endif

    @Environment(\.theme) private var theme
    @Namespace private var pill
    let suggestions: [ProjectMention]
    let highlighted: ProjectMention?
    let identifier: String
    let pick: (ProjectMention) -> Void
    let handOff: ((ProjectMention) -> Void)?

    public init(
        suggestions: [ProjectMention], highlighted: ProjectMention?, identifier: String, pick: @escaping (ProjectMention) -> Void,
        handOff: ((ProjectMention) -> Void)? = nil,
    ) {
        self.suggestions = suggestions
        self.highlighted = highlighted
        self.identifier = identifier
        self.pick = pick
        self.handOff = handOff
    }

    public var body: some View {
        ScrollViewReader { proxy in
            ComposerChoices {
                VStack(spacing: 1) {
                    ForEach(suggestions) { target in
                        Button { pick(target) } label: { row(target, highlighted: target.id == highlighted?.id) }
                            .buttonStyle(PressScaleStyle(scale: 0.98))
                            .modifier(HandOffChoice(target: target, pick: pick, handOff: handOff))
                            .accessibilityIdentifier("\(identifier).\(AccessibilityIdentifier.token(target.id))")
                    }
                }
                .animation(theme.motion.snappy, value: highlighted?.id)
                .padding(5)
            }
            .onChange(of: highlighted?.id) { _, id in
                if let id { proxy.scrollTo(id) }
            }
        }
        .raised(Radius.lg, fill: theme.colors.lifted, elevation: .lifted)
        .transition(.scale(scale: 0.96, anchor: .bottomLeading).combined(with: .opacity))
    }

    private func row(_ target: ProjectMention, highlighted: Bool) -> some View {
        HStack(spacing: Self.spacing) {
            switch target.kind {
            case .person: PersonAvatar(name: target.name, key: target.id, size: Self.face)
            case let .terminal(kind): AgentMark(kind: kind, size: Self.face)
            }
            Text(target.name).appTextStyle(.body).fontWeight(.medium).foregroundStyle(theme.colors.ink)
                .lineLimit(1).layoutPriority(1)
            if let detail = target.detail {
                Text(detail).appTextStyle(.caption).fontWeight(.regular).foregroundStyle(theme.colors.inkFaint)
                    .lineLimit(1).truncationMode(.middle)
            }
            Spacer(minLength: 4)
            if highlighted {
                Image(icon: .return).font(scaled: Self.returnGlyph, weight: .bold).foregroundStyle(theme.colors.inkFaint)
            }
        }
        .padding(.horizontal, Self.inset)
        .frame(minHeight: Self.height)
        .background {
            if highlighted {
                SelectionPill(namespace: pill, radius: Radius.lg - 5)
            }
        }
        .contentShape(Rectangle())
    }
}

private struct HandOffChoice: ViewModifier {
    let target: ProjectMention
    let pick: (ProjectMention) -> Void
    let handOff: ((ProjectMention) -> Void)?

    func body(content: Content) -> some View {
        if let handOff {
            content
                .accessibilityAction(named: Text("Hand off", bundle: .module)) { handOff(target) }
            #if os(iOS)
                .contextMenu {
                    Button { pick(target) } label: {
                        Label { Text("Mention", bundle: .module) } icon: { Image(icon: ChatSymbol.mention) }
                    }
                    Button { handOff(target) } label: {
                        Label { Text("Hand off", bundle: .module) } icon: { Image(icon: ChatSymbol.handOff) }
                    }
                }
            #endif
        } else {
            content
        }
    }
}
