import KodosiBridge
import KodosiDesign
import SwiftUI

struct ProjectComposer: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    let projectId: String
    @Bindable var state: ProjectViewState
    let targets: [ProjectMention]
    @State private var completion = ProjectMentionCompletion()
    @State private var focused = false
    @State private var focusRequest = 0

    var body: some View {
        let query = completion.query(in: state.message, focused: focused)
        let suggestions = completion.suggestions(for: query, targets: targets)
        VStack(spacing: 6) {
            if state.returnedPost != nil {
                ProjectPostRecovery(state: state)
            } else if let failure = state.failure ?? state.readFailure {
                CautionNote(message: failure, identifier: "project.failure") {
                    state.failure = nil
                    state.readFailure = nil
                }
                .transition(AnyTransition.rise)
            }
            if !suggestions.isEmpty {
                ProjectMentionSuggestions(suggestions: suggestions, highlighted: completion.current(in: suggestions), identifier: "project.mention") {
                    completion.pick($0, in: &state.message)
                    focusRequest += 1
                }
            }
            HStack(alignment: .bottom, spacing: 4) {
                IconButton(title: "Mention someone or a session", symbol: .at, identifier: "project.message.mention", size: 30) {
                    completion.start(in: &state.message)
                    focusRequest += 1
                    focused = true
                }
                ComposerTextField(
                    text: $state.message,
                    placeholder: String(localized: "Message the project"),
                    maxLines: 6,
                    identifier: "project.message.input",
                    accessibilityLabel: String(localized: "Message the project"),
                    isFocused: focused,
                    focusRequest: .init(focusRequest),
                    onFocusChange: { focused = $0 },
                    onSubmit: {
                        if completion.submit(&state.message, suggestions: suggestions), state.canPost {
                            send()
                        }
                    },
                    onTab: {
                        guard let target = completion.current(in: suggestions) else { return false }
                        completion.pick(target, in: &state.message)
                        return true
                    },
                    onMove: { completion.move(by: $0, in: suggestions) },
                    onEscape: { completion.dismiss(in: state.message, focused: focused) },
                )
                .padding(.vertical, 7)
                SendKey(enabled: state.canPost, working: state.sending, action: send)
                    .accessibilityLabel(Text("Send message")).accessibilityIdentifier("project.message.send")
                    .animation(theme.motion.snappy, value: state.canPost)
            }
            .composerField(focused: focused)
        }
        .padding(.horizontal, 10).padding(.bottom, 10).padding(.top, 4)
        .onChange(of: query) { completion.queryChanged() }
        .animation(theme.motion.snappy, value: suggestions)
        .animation(theme.motion.hover, value: focused)
        .animation(theme.motion.spring, value: state.failure ?? state.readFailure)
    }

    private func send() {
        completion.sent()
        deps.projects.post(in: projectId)
    }
}
