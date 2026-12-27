import SwiftUI
import WebKit

/// A built-in page fills the available space. Only its contents scroll.
struct HostedPageView: View {
    let page: HostedPage
    let takesInput: Bool
    /// The person asked for it, so a computer gives it the keyboard.
    var asked = true
    #if os(iOS)
        @Environment(\.scenePhase) private var scenePhase
        @State private var document = ScrollPosition(edge: .top)
        @State private var resetTopScheduled = false
    #endif

    var body: some View {
        WebView(page.page)
            .webViewLinkPreviews(.disabled)
            .webViewBackForwardNavigationGestures(.disabled)
            .webViewMagnificationGestures(.disabled)
            .webViewContentBackground(.hidden)
        #if os(macOS)
            .background(PageKeyboard(scheme: page.scheme, ready: takesInput, asked: asked))
        #endif
            .allowsHitTesting(takesInput)
        #if os(iOS)
            // WebKit moves the whole page up to show the caret above the keyboard, hiding its top.
            .webViewScrollPosition($document)
            .webViewOnScrollGeometryChange(for: Bool.self) { $0.contentOffset.y > -$0.contentInsets.top } action: { _, moved in
                guard moved, !resetTopScheduled else { return }
                resetTopScheduled = true
                Task { @MainActor in
                    resetTopScheduled = false
                    withTransaction(\.disablesAnimations, true) { document.scrollTo(edge: .top) }
                }
            }
            // An app that goes away does not hear where the pen is lifted.
            .onChange(of: scenePhase) { _, phase in
                if phase == .inactive { page.call("pen.cancel()") }
            }
        #endif
    }
}
