#if os(macOS)
    import AppKit
#endif
import SwiftUI
import WebKit

public struct NotesView: View {
    @Environment(\.theme) private var theme
    @Environment(\.self) private var environment
    @Environment(\.onScreen) private var onScreen
    #if os(iOS)
        @ScaledMetric(relativeTo: .body) private var textSize: CGFloat = 100
        @State private var document = ScrollPosition(edge: .top)
        @State private var resetTopScheduled = false
    #endif
    let notes: MyNotes
    var targets: [NotesTarget]
    var onSend: ((String, NotesSharePayload) async -> Bool)?
    var onShare: ((NotesSharePayload) -> Void)?
    var onOpenUrl: ((URL) -> Void)?
    @State private var page: NotesPage?
    @State private var slow = false

    public init(
        notes: MyNotes,
        targets: [NotesTarget] = [],
        onSend: ((String, NotesSharePayload) async -> Bool)? = nil,
        onShare: ((NotesSharePayload) -> Void)? = nil,
        onOpenUrl: ((URL) -> Void)? = nil,
    ) {
        self.notes = notes
        self.targets = targets
        self.onSend = onSend
        self.onShare = onShare
        self.onOpenUrl = onOpenUrl
    }

    public var body: some View {
        ZStack {
            if let page {
                let takesInput = notes.raised && page.ready
                WebView(page.page)
                    .webViewLinkPreviews(.disabled)
                    .webViewBackForwardNavigationGestures(.disabled)
                    .webViewMagnificationGestures(.disabled)
                    .webViewContentBackground(.hidden)
                #if os(macOS)
                    .background(NotesKeyboard(given: takesInput))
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
                #endif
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
        .onAppear {
            if page == nil {
                page = notes.enter(
                    look: look,
                    scale: scale,
                    targets: targets,
                    onSend: onSend,
                    onShare: onShare,
                    onOpenUrl: onOpenUrl,
                )
            }
            page?.watch(onScreen && notes.raised)
        }
        .onChange(of: notes.notebook) {
            page = notes.enter(
                look: look,
                scale: scale,
                targets: targets,
                onSend: onSend,
                onShare: onShare,
                onOpenUrl: onOpenUrl,
            )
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
        .onChange(of: look) { _, look in page?.restyle(look) }
        .onChange(of: scale) { _, scale in page?.rescale(scale) }
        .onChange(of: targets) { _, targets in page?.setTargets(targets) }
    }

    private var ready: Bool {
        page?.ready == true
    }

    private var look: [String: String] {
        theme.look(in: environment)
    }

    private var scale: Double {
        #if os(iOS)
            Double(textSize) / 100
        #else
            Double(theme.textScale)
        #endif
    }
}

/// What the page of Notes lies on, also before it has drawn.
public struct NotesGround: View {
    @Environment(\.theme) private var theme

    public init() {}

    public var body: some View {
        theme.colors.surface
    }
}

#if os(macOS)
    private struct NotesKeyboard: NSViewRepresentable {
        let given: Bool

        func makeNSView(context _: Context) -> Probe {
            Probe()
        }

        func updateNSView(_ probe: Probe, context _: Context) {
            probe.give(given)
        }

        final class Probe: NSView {
            private var given = false

            func give(_ given: Bool) {
                guard given != self.given else { return }
                self.given = given
                settleSoon()
            }

            override func hitTest(_: NSPoint) -> NSView? {
                nil
            }

            override func viewDidMoveToWindow() {
                super.viewDidMoveToWindow()
                settleSoon()
            }

            private func settleSoon() {
                Task { [weak self] in
                    await Task.yield()
                    self?.settle()
                }
            }

            private func settle() {
                guard given, let window, let page = window.contentView?.notesWebView,
                      (window.firstResponder as? NSView)?.isDescendant(of: page) != true
                else { return }
                window.makeFirstResponder(page)
            }
        }
    }
#endif
