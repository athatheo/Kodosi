import KodosiBridge
import SwiftUI

public struct DosiInput: View {
    @Environment(DosiPlace.self) private var place
    @Environment(\.theme) private var theme
    @Binding private var text: String
    @State private var selection: TextSelection?
    @State private var mentions = ProjectMentionCompletion()
    private let prompt: String
    private let focused: FocusState<Bool>.Binding
    private let enabled: Bool
    private let submit: () -> Void
    private let cancel: (() -> Void)?

    public init(_ prompt: String, text: Binding<String>, focused: FocusState<Bool>.Binding, enabled: Bool,
                submit: @escaping () -> Void, cancel: (() -> Void)? = nil)
    {
        self.prompt = prompt
        _text = text
        self.focused = focused
        self.enabled = enabled
        self.submit = submit
        self.cancel = cancel
    }

    private var caret: String.Index? {
        ProjectMentionCompletion.caret(in: text, selection: selection)
    }

    private var prefix: String {
        caret.map { String(text[..<$0]) } ?? ""
    }

    public var body: some View {
        let query = mentions.query(in: prefix, focused: focused.wrappedValue)
        let suggestions: [ProjectMention] = query.map { query in
            let targets = place.sessions().compactMap { session -> ProjectMention? in
                guard !session.hidden, session.status == .running, session.agent.isAgent else { return nil }
                return ProjectMention(id: session.id, name: session.name, detail: session.hostLabel, kind: .terminal(session.agent))
            }
            return ProjectMentions.suggestions(for: query, in: targets)
        } ?? []
        VStack(alignment: .leading, spacing: 3) {
            if !suggestions.isEmpty {
                ProjectMentionSuggestions(suggestions: suggestions, highlighted: mentions.current(in: suggestions), identifier: "dosi.mention", pick: pick)
            }
            TextField(prompt, text: $text, selection: $selection, axis: .vertical)
                .textFieldStyle(.plain).tint(theme.colors.accent).focused(focused)
            #if os(macOS)
                .lineLimit(1 ... 8).appTextStyle(.callout)
            #else
                .lineLimit(1 ... 6).appTextStyle(.body)
            #endif
                .foregroundStyle(theme.colors.ink).padding(.vertical, 7).disabled(!enabled)
                .accessibilityIdentifier("dosi.input")
                .onKeyPress(.return, phases: .down) { press in
                    guard press.modifiers.isDisjoint(with: [.shift, .option]) else { return .ignored }
                    if let target = mentions.current(in: suggestions) {
                        pick(target)
                    } else {
                        submit()
                    }
                    return .handled
                }
                .onKeyPress(.tab) {
                    guard let target = mentions.current(in: suggestions) else { return .ignored }
                    pick(target)
                    return .handled
                }
                .onKeyPress(.upArrow) { mentions.move(by: -1, in: suggestions) ? .handled : .ignored }
                .onKeyPress(.downArrow) { mentions.move(by: 1, in: suggestions) ? .handled : .ignored }
                .onKeyPress(.escape) {
                    if mentions.dismiss(in: prefix, focused: focused.wrappedValue) {
                        return .handled
                    }
                    guard let cancel else { return .ignored }
                    cancel()
                    return .handled
                }
        }
        .onChange(of: query) { mentions.queryChanged() }
    }

    private func pick(_ target: ProjectMention) {
        guard let caret else { return }
        let picked = ProjectMentions.completion(in: text, at: caret, with: target)
        text = picked.text
        selection = TextSelection(insertionPoint: text.index(text.startIndex, offsetBy: picked.offset))
        _ = mentions.dismiss(in: String(text.prefix(picked.offset)), focused: true)
        focused.wrappedValue = true
    }
}
