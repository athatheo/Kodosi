import KodosiBridge
import SwiftUI
#if os(iOS)
    import UIKit
#endif

struct NotesActions {
    var reportSketch: @MainActor () -> Void = {}
    let openChat: @MainActor (String?) -> Bool
    let newSession: (@MainActor () -> Void)?
    let share: @MainActor (String) -> Void
    let openUrl: @MainActor (URL) -> Void
}

public struct NotesView: View {
    @Environment(\.theme) private var theme
    @Environment(\.onScreen) private var onScreen
    @Environment(\.reportContent) private var reportContent
    private var dress = PageDress()
    let notes: MyNotes
    let actions: NotesActions
    @State private var page: NotesPage?
    @State private var slow = false

    /// `openChat` shows the chat of a session, or of Dosi without one. It says whether there is such a chat.
    public init(
        notes: MyNotes,
        openChat: @escaping @MainActor (_ session: String?) -> Bool,
        onNewSession: (@MainActor () -> Void)?,
        onShare: @escaping @MainActor (String) -> Void,
        onOpenUrl: @escaping @MainActor (URL) -> Void,
    ) {
        self.notes = notes
        actions = NotesActions(openChat: openChat, newSession: onNewSession, share: onShare, openUrl: onOpenUrl)
    }

    public var body: some View {
        ZStack {
            if let page {
                HostedPageView(page: page, takesInput: notes.raised && page.ready)
            }
            if slow, !ready {
                Spinner(size: 18).transition(.opacity)
            }
        }
        .animation(theme.motion.fade, value: slow && !ready)
        .task(id: ready) {
            slow = false
            guard !ready, await (try? Task.sleep(for: .seconds(1))) != nil else { return }
            slow = true
        }
        .onChange(of: notes.notebook, initial: true) {
            var configured = actions
            configured.reportSketch = { [reportContent] in reportContent(.sketch, "") }
            page = notes.enter(look: dress.look, scale: dress.scale, actions: configured)
            page?.watch(onScreen && notes.raised)
        }
        .onDisappear {
            if let page {
                page.watch(false)
                notes.leave(page)
            }
            page = nil
        }
        .onChange(of: onScreen && notes.raised) { _, active in page?.watch(active) }
        .onChange(of: dress.look) { _, look in page?.restyle(look) }
        .onChange(of: dress.scale) { _, scale in page?.rescale(scale) }
    }

    private var ready: Bool {
        page?.ready == true
    }
}

public struct NotesGround: View {
    @Environment(\.theme) private var theme

    public init() {}

    public var body: some View {
        theme.colors.surface
    }
}

#if os(iOS)
    public extension NotesView {
        static func share(_ text: String) {
            present(text, cleanup: {})
        }

        internal static func share(_ file: URL) {
            present(file) { FileCopy.remove([file]) }
        }

        private static func present(_ item: Any, cleanup: @escaping @Sendable () -> Void) {
            guard let scene = UIApplication.shared.connectedScenes.first(where: { $0.activationState == .foregroundActive }) as? UIWindowScene,
                  let root = scene.windows.first(where: \.isKeyWindow)?.rootViewController
            else { return cleanup() }
            var presenter = root
            while let presented = presenter.presentedViewController {
                presenter = presented
            }
            guard presenter.viewIfLoaded?.window != nil, !presenter.isBeingDismissed else { return cleanup() }
            let controller = UIActivityViewController(activityItems: [item], applicationActivities: nil)
            controller.completionWithItemsHandler = { _, _, _, _ in cleanup() }
            if let popover = controller.popoverPresentationController {
                popover.sourceView = presenter.view
                popover.sourceRect = CGRect(x: presenter.view.bounds.midX, y: 80, width: 1, height: 1)
                popover.permittedArrowDirections = .up
            }
            presenter.present(controller, animated: true)
        }
    }
#endif
