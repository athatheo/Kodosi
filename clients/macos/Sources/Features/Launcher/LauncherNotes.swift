import KodosiBridge
import KodosiDesign
import SwiftUI

/// What a person should know before the session starts.
struct LauncherNotes: View {
    @Environment(\.theme) private var theme
    let project: String?
    let members: [ProjectMemberEntry]
    /// The agent keeps one conversation for the terminal and another one for the chat.
    let separate: Bool
    /// There while the computer or this Mac is offline.
    let reconnect: (() -> Void)?

    var body: some View {
        let colors = theme.colors
        let shared = project != nil && !members.isEmpty
        VStack(spacing: 0) {
            if let reconnect {
                strip(colors.band) {
                    Image(icon: .warning).font(scaled: 12, weight: .semibold).foregroundStyle(colors.caution)
                    Text("Offline").foregroundStyle(colors.caution)
                        .accessibilityIdentifier("launcher.offline")
                    Spacer(minLength: 8)
                    Button("Try again", action: reconnect)
                        .buttonStyle(.kodosi(.ghost, size: .small))
                        .accessibilityIdentifier("launcher.offline.retry")
                }
            }
            if let project, shared {
                let names = members.map(\.personName).formatted(.list(type: .and))
                strip(colors.accentSoft) {
                    Image(icon: .shared.fill).font(scaled: 12, weight: .semibold)
                    Text("Shared in \(project). \(names) can view and type in this session.")
                }
                .foregroundStyle(colors.accentStrong)
                .accessibilityIdentifier("launcher.project.shared")
            }
            if separate {
                strip(colors.band) { Text("Terminal and chat use separate conversations.") }
                    .foregroundStyle(colors.inkMuted)
                    .accessibilityIdentifier("launcher.start.note")
            }
        }
        .animation(theme.motion.fade, value: [reconnect != nil, shared, separate])
    }

    private func strip(_ fill: Color, @ContentBuilder content: () -> some View) -> some View {
        HStack(spacing: 7, content: content)
            .appTextStyle(.footnote)
            .fixedSize(horizontal: false, vertical: true)
            .padding(.horizontal, 16)
            .padding(.vertical, 7)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(fill)
            .overlay(alignment: .top) { Hairline() }
            .transition(.opacity)
    }
}
