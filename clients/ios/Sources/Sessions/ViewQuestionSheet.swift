import KodosiBridge
import KodosiDesign
import SwiftUI

/// Asks whether an agent opens in its terminal or its chat before it starts. Picking a view
/// starts it there.
struct ViewQuestionSheet: View {
    @Environment(\.theme) private var theme
    @Environment(\.dismiss) private var dismiss
    let agent: AgentInfo
    let chat: Bool
    let answer: (_ chat: Bool, _ always: Bool) -> Void
    @State private var always = true

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 18) {
                    Text("Choose how \(agent.kind.label) opens.").appTextStyle(.body).foregroundStyle(theme.colors.inkMuted)
                        .fixedSize(horizontal: false, vertical: true)
                        .padding(.horizontal, 4)
                    ListGroup {
                        option(.terminal)
                        option(.chat)
                    }
                    ListGroup(footer: "You can change it later when you start a session.") {
                        Toggle(isOn: $always) { Text("Make this my default for every agent") }
                            .toggleStyle(KodosiSwitchStyle())
                            .padding(.horizontal, 14).padding(.vertical, 8)
                            .frame(minHeight: 52)
                            .accessibilityIdentifier("terminals.new.question.always")
                    }
                }
                .padding(20)
                .frame(maxWidth: 560, alignment: .leading)
                .frame(maxWidth: .infinity)
            }
            .background(theme.colors.surface)
            .accessibilityIdentifier("terminals.new.question")
            .navigationTitle("Terminal or chat?")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }
                        .buttonStyle(.kodosi(.ghost, size: .small))
                        .fixedSize()
                        .accessibilityIdentifier("terminals.new.question.cancel")
                }
                .sharedBackgroundVisibility(.hidden)
            }
        }
        .presentationDetents([.medium, .large])
        .kodosiSheet()
        .sensoryFeedback(.selection, trigger: always)
    }

    private func option(_ face: SessionFace) -> some View {
        let current = face == SessionFace(chat: chat)
        return Button { answer(face == .chat, always) } label: {
            HStack(spacing: 12) {
                IconTile(symbol: face.symbol, tint: agent.kind.tint, size: 28)
                VStack(alignment: .leading, spacing: 2) {
                    Text(verbatim: face.label).appTextStyle(.body).foregroundStyle(theme.colors.ink)
                    Text(verbatim: face.opening(ownChat: agent.ownChat)).appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
                        .fixedSize(horizontal: false, vertical: true)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                if current {
                    Image(icon: .check).font(scaled: 13, weight: .bold).foregroundStyle(theme.colors.accentStrong)
                }
            }
            .padding(.horizontal, 14).padding(.vertical, 10)
            .frame(maxWidth: .infinity, minHeight: 52, alignment: .leading)
            .contentShape(Rectangle())
        }
        .buttonStyle(ListRowButtonStyle())
        .accessibilityLabel(Text(verbatim: face.label))
        .accessibilityHint(Text(verbatim: face.opening(ownChat: agent.ownChat)))
        .accessibilityAddTraits(current ? .isSelected : [])
        .accessibilityIdentifier("terminals.new.question.\(face.rawValue)")
    }
}
