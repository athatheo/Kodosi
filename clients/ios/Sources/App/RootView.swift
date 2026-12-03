import KodosiBridge
import KodosiDesign
import SwiftUI

enum AppStore {
    static let page = URL(string: "https://apps.apple.com/app/id6834757262")!
}

struct RootView: View {
    @Environment(AppModel.self) private var model
    @Environment(\.theme) private var theme
    @Environment(\.scenePhase) private var scenePhase
    @Environment(\.onScreen) private var onScreen
    @Environment(\.openURL) private var openURL
    @Environment(\.wideLayout) private var wide
    @AppStorage(BarLayout.storageKey) private var layout = BarLayout()

    private var screen: Screen {
        switch model.phase {
        case .launching: .launching
        case let .failed(message): .failed(message)
        case .ready:
            if model.account.isReady {
                .main
            } else if model.account.restoringNote != nil {
                .restoring
            } else if model.account.needsOnboarding {
                .onboarding
            } else {
                .launching
            }
        }
    }

    /// My notes is a sheet where the app has no key for it in a bar: before the sign-in is back, and on a phone
    /// whose bar holds other places.
    private var notesInSheet: Bool {
        screen != .main || (!wide && !layout.keyed.contains(.notes))
    }

    var body: some View {
        ZStack {
            GroundBackdrop()
            switch screen {
            case .launching:
                LaunchView().transition(.opacity)
            case let .failed(message):
                StartFailureView(message: message, retry: model.retry).transition(.opacity)
            case .restoring:
                RestoringView().transition(.opacity)
            case .onboarding:
                OnboardingView().transition(.opacity.combined(with: .scale(scale: 0.98)))
            case .main:
                MainTabView()
                    .environment(\.onScreen, onScreen && !model.lock.locked)
                    .transition(.opacity)
            }
        }
        .animation(theme.motion.fade, value: screen)
        .myNotes(sheet: notesInSheet)
        .overlay(alignment: .top) {
            if screen == .main || screen == .onboarding, model.updateRequired, !model.updateNoticeDismissed {
                NoticePill(message: String(localized: "Update Kodosi to connect."), identifier: "notice.update",
                           action: { openURL(AppStore.page) }, actionTitle: Text("Update"),
                           dismiss: { model.updateNoticeDismissed = true })
                    .padding(.horizontal, 16)
                    .padding(.top, 8)
                    .transition(.move(edge: .top).combined(with: .opacity))
            } else {
                NoticeBanner()
            }
        }
        .background {
            LockWindow(covers: (screen == .main || model.notes.raised) && model.lock.covers(scenePhase), locked: model.lock.locked) {
                LockCover().environment(model).kodosiTheme()
            }
        }
        .background {
            SharingQuestionWindow(
                approvals: model.approvals, lock: model.lock, asking: model.approvals.current?.id, locked: model.lock.locked,
            )
        }
        .onChange(of: model.lock.locked) { _, locked in
            if !locked {
                model.projects.markShownRead()
            }
        }
    }

    private enum Screen: Equatable {
        case launching
        case failed(String)
        case restoring
        case onboarding
        case main
    }
}

struct LaunchView: View {
    var body: some View {
        KodosiWordmark(size: 26)
            .accessibilityIdentifier("launch.wordmark")
    }
}

struct RestoringView: View {
    @Environment(AppModel.self) private var model
    @Environment(\.theme) private var theme

    private var updates: Bool {
        model.account.restoring == "updateRequired"
    }

    var body: some View {
        VStack(spacing: 20) {
            if updates {
                IconTile(symbol: .download, tint: theme.colors.accent, size: 56)
            } else {
                KodosiWordmark(size: 26)
            }
            VStack(spacing: 8) {
                Text("Signing in again")
                    .appTextStyle(.title)
                    .foregroundStyle(theme.colors.ink)
                Text(verbatim: model.account.restoringNote ?? "")
                    .appTextStyle(.body)
                    .foregroundStyle(theme.colors.inkMuted)
                    .multilineTextAlignment(.center)
            }
            if updates {
                Link(destination: AppStore.page) { Text("Update") }
                    .buttonStyle(.kodosi(.primary, size: .large))
                    .accessibilityIdentifier("launch.restoring.update")
            } else {
                Button("Try again") { model.account.retryConnection() }
                    .buttonStyle(.kodosi(.secondary, size: .small))
                    .accessibilityIdentifier("launch.restoring.retry")
            }
            NotesKey()
        }
        .padding(32)
        .frame(maxWidth: 420)
        .accessibilityIdentifier("launch.restoring")
    }
}

struct StartFailureView: View {
    @Environment(\.theme) private var theme
    let message: String
    let retry: () -> Void

    var body: some View {
        VStack(spacing: 20) {
            IconTile(symbol: .warning, tint: theme.colors.caution, size: 56)
            VStack(spacing: 8) {
                Text("Kodosi stopped")
                    .appTextStyle(.title)
                    .foregroundStyle(theme.colors.ink)
                Text(message)
                    .appTextStyle(.body)
                    .foregroundStyle(theme.colors.inkMuted)
                    .multilineTextAlignment(.center)
            }
            Button("Start again", action: retry)
                .buttonStyle(.kodosi(.primary, size: .large))
                .accessibilityIdentifier("launch.retry")
        }
        .padding(32)
        .frame(maxWidth: 420)
    }
}

struct NoticeBanner: View {
    @Environment(NoticeCenter.self) private var notices
    @Environment(\.theme) private var theme

    var body: some View {
        ZStack {
            if let notice = notices.current {
                NoticePill(message: notice.message, identifier: "notice", sign: notice.done ? .status(.done) : .caution) {
                    notices.dismiss(notice)
                }
                .padding(.horizontal, 16)
                .padding(.top, 8)
                .transition(.move(edge: .top).combined(with: .opacity))
                .task(id: notice.id) {
                    if notice.done {
                        AccessibilityNotification.Announcement(notice.message).post()
                    }
                    try? await Task.sleep(for: .seconds(6))
                    notices.dismiss(notice)
                }
                .sensoryFeedback(notice.done ? .success : .warning, trigger: notice.id)
            }
        }
        .animation(theme.motion.spring, value: notices.current)
    }
}
