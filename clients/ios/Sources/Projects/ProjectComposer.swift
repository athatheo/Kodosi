import KodosiBridge
import KodosiDesign
import SwiftUI

struct ProjectComposer: View {
    @Environment(AppModel.self) private var model
    @Environment(\.theme) private var theme
    @Environment(\.verticalSizeClass) private var height
    let projectId: String
    let targets: [ProjectMention]
    @State private var completion = ProjectMentionCompletion()
    @FocusState private var focused: Bool

    var body: some View {
        @Bindable var state = model.projects.view(projectId)
        let suggestions = completion.suggestions(in: state.message, focused: focused, targets: targets)
        let compact = height == .compact && focused
        let recovering = state.returnedPost != nil || state.failure != nil
        VStack(spacing: 8) {
            if !compact {
                if state.returnedPost != nil {
                    ProjectPostRecovery(state: state)
                } else if let failure = state.failure {
                    failureNote(failure, state: state)
                }
            }
            ComposerStack {
                if !suggestions.isEmpty {
                    ProjectMentionSuggestions(suggestions: suggestions, highlighted: completion.current(in: suggestions), identifier: "projects.mention") {
                        completion.pick($0, in: &state.message)
                    }
                }
                HStack(alignment: .bottom, spacing: 4) {
                    IconButton(title: "Mention someone or a session", symbol: .at, identifier: "projects.composer.mention", size: 34) {
                        completion.start(in: &state.message)
                        focused = true
                    }
                    TextField("Message the project", text: $state.message, axis: .vertical)
                        .textFieldStyle(.plain)
                        .tint(theme.colors.accent)
                        .lineLimit(1 ... (compact ? 2 : 6))
                        .appTextStyle(.body)
                        .foregroundStyle(theme.colors.ink)
                        .focused($focused)
                        .padding(.vertical, 7)
                        .accessibilityLabel(Text("Message the project"))
                        .accessibilityIdentifier("projects.composer.input")
                        .projectComposerKeys($completion, state: state, focused: focused, suggestions: suggestions, send: send)
                    if compact, recovering {
                        IconButton(title: "Hide keyboard", symbol: .hideKeyboard, identifier: "projects.composer.hide", size: 34) {
                            focused = false
                        }
                    }
                    SendKey(enabled: state.canPost, working: state.sending, size: 34, action: send)
                        .accessibilityLabel(Text("Send message"))
                        .accessibilityIdentifier("projects.composer.send")
                        .animation(theme.motion.snappy, value: state.canPost)
                }
                .composerField(focused: focused)
                .animation(theme.motion.hover, value: focused)
            }
        }
        .padding(.horizontal, 12)
        .padding(.top, 6)
        .padding(.bottom, 8)
        .frame(maxWidth: 760)
        .frame(maxWidth: .infinity)
        .animation(theme.motion.snappy, value: suggestions)
        .animation(theme.motion.spring, value: state.failure)
        .onChange(of: height == .compact && recovering) { _, needsRoom in
            if needsRoom { focused = false }
        }
        .sensoryFeedback(.impact(weight: .light), trigger: state.sent)
    }

    private func failureNote(_ failure: String, state: ProjectViewState) -> some View {
        CautionNote(message: failure, lines: 3, identifier: "projects.composer.failure") {
            state.failure = nil
        } actions: {
            Button("Try again", action: send)
                .buttonStyle(.kodosi(.tinted, size: .small))
                .accessibilityIdentifier("projects.composer.retry")
        }
        .transition(AnyTransition.rise)
    }

    private func send() {
        completion.sent()
        model.projects.post(in: projectId)
    }
}
