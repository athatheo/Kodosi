import KodosiBridge
import KodosiDesign
import SwiftUI

struct SignInView: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    var title: LocalizedStringKey = "Sign in to work together"
    var message: LocalizedStringKey = "Your sessions stay on this Mac. Sign in to share them."

    var body: some View {
        if let note = deps.account.restoringNote {
            EmptyState(title: "Signing in again", note: note) { TogetherArt() } actions: { actions }
        } else {
            EmptyState(title: title, message: message) { TogetherArt() } actions: { actions }
        }
    }

    private var actions: some View {
        VStack(spacing: 12) {
            if deps.account.restoring == "updateRequired", deps.updater.started {
                Button(deps.updater.actionTitle) { deps.updater.restart() }
                    .buttonStyle(.kodosi(.primary, size: .large)).accessibilityIdentifier("account.update")
            } else if deps.account.restoring != nil {
                Button("Try again") { deps.account.retryConnection() }
                    .buttonStyle(.kodosi(.primary, size: .large)).accessibilityIdentifier("account.retry")
            } else {
                Button(deps.signInPrompt ?? String(localized: "Sign in")) { deps.beginSignIn() }
                    .buttonStyle(.kodosi(.primary, size: .large)).disabled(deps.account.signingIn)
                    .accessibilityIdentifier("account.signIn")
            }
            Label("Encrypted end to end", icon: .lock.fill).appTextStyle(.caption).foregroundStyle(theme.colors.inkFaint)
        }
    }
}
