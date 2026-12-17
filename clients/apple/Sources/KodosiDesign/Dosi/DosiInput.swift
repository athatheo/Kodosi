import KodosiBridge
import SwiftUI

public struct DosiInput: View {
    @Environment(DosiPlace.self) private var place
    @Environment(\.theme) private var theme
    @Binding private var text: String
    @State private var selection: TextSelection?
    #if os(macOS)
        @State private var caretUTF16: Int?
        @State private var caretRequest: (utf16: Int, token: Int)?
        @State private var caretToken = 0
        @State private var localFocusRequest = 0
    #endif
    @State private var mentions = ProjectMentionCompletion()
    private let prompt: String
    #if os(macOS)
        @Binding private var focused: Bool
        private let externalFocusRequest: Int
    #else
        @Environment(\.verticalSizeClass) private var height
        private let focused: FocusState<Bool>.Binding
    #endif
    private let enabled: Bool
    private let submit: () -> Void
    private let cancel: (() -> Void)?

    #if os(macOS)
        public init(_ prompt: String, text: Binding<String>, focused: Binding<Bool>, focusRequest: Int = 0, enabled: Bool,
                    submit: @escaping () -> Void, cancel: (() -> Void)? = nil)
        {
            self.prompt = prompt
            _text = text
            _focused = focused
            externalFocusRequest = focusRequest
            self.enabled = enabled
            self.submit = submit
            self.cancel = cancel
        }
    #else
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
    #endif

    private var caret: String.Index? {
        #if os(macOS)
            caretUTF16.flatMap { ProjectMentions.index(utf16Offset: $0, in: text) } ?? text.endIndex
        #else
            ProjectMentionCompletion.caret(in: text, selection: selection)
        #endif
    }

    public var body: some View {
        #if os(macOS)
            let query = mentions.query(in: text, utf16Caret: caretUTF16 ?? text.utf16.count, focused: focused)
        #else
            let query = mentions.query(in: text, upTo: caret, focused: focused.wrappedValue)
        #endif
        let suggestions: [ProjectMention] = query.map { query in
            let targets = place.sessions().compactMap { session -> ProjectMention? in
                guard !session.hidden, session.status == .running, session.agent.isAgent else { return nil }
                return ProjectMention(id: session.id, name: session.name, detail: session.hostLabel, kind: .terminal(session.agent))
            }
            return ProjectMentions.suggestions(for: query, in: targets)
        } ?? []
        ComposerStack(spacing: 3) {
            if !suggestions.isEmpty {
                ProjectMentionSuggestions(suggestions: suggestions, highlighted: mentions.current(in: suggestions), identifier: "dosi.mention", pick: pick)
            }
            #if os(macOS)
                ComposerTextField(
                    text: $text,
                    placeholder: prompt,
                    enabled: enabled,
                    maxLines: 8,
                    identifier: "dosi.input",
                    isFocused: focused,
                    focusRequest: .init(externalFocusRequest + localFocusRequest),
                    caretRequest: caretRequest,
                    onFocusChange: { isFocused in
                        if focused != isFocused {
                            focused = isFocused
                        }
                    },
                    onCaretChange: { caretUTF16 = $0 },
                    onSubmit: {
                        if let target = mentions.current(in: suggestions) {
                            pick(target)
                        } else {
                            submit()
                        }
                    },
                    onTab: {
                        guard let target = mentions.current(in: suggestions) else { return false }
                        pick(target)
                        return true
                    },
                    onMove: { mentions.move(by: $0, in: suggestions) },
                    onEscape: {
                        if mentions.dismiss(query: query) {
                            return true
                        }
                        guard let cancel else { return false }
                        cancel()
                        return true
                    },
                )
                .padding(.vertical, 7)
            #else
                TextField(prompt, text: $text, selection: $selection, axis: .vertical)
                    .textFieldStyle(.plain).tint(theme.colors.accent).focused(focused)
                    .lineLimit(1 ... (height == .compact && focused.wrappedValue ? 2 : 6)).appTextStyle(.body)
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
                        if mentions.dismiss(query: query) {
                            return .handled
                        }
                        guard let cancel else { return .ignored }
                        cancel()
                        return .handled
                    }
            #endif
        }
        .onChange(of: query) { mentions.queryChanged() }
    }

    private func pick(_ target: ProjectMention) {
        guard let caret else { return }
        let picked = ProjectMentions.completion(in: text, at: caret, with: target)
        text = picked.text
        #if os(macOS)
            caretToken += 1
            caretRequest = (picked.utf16Offset, caretToken)
            localFocusRequest += 1
        #else
            selection = TextSelection(insertionPoint: text.index(text.startIndex, offsetBy: picked.offset))
            focused.wrappedValue = true
        #endif
        let pickedIndex = text.index(text.startIndex, offsetBy: picked.offset)
        _ = mentions.dismiss(query: ProjectMentions.query(in: text, upTo: pickedIndex))
    }
}
