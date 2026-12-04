#if os(macOS)
    import AppKit
#endif
import SwiftUI
import WebKit

public struct NotesView: View {
    @Environment(\.theme) private var theme
    @Environment(\.self) private var environment
    #if os(iOS)
        @ScaledMetric(relativeTo: .body) private var textSize: CGFloat = 100
        @State private var document = ScrollPosition(edge: .top)
    #endif
    let notes: MyNotes
    @State private var page: NotesPage?
    @State private var slow = false

    public init(notes: MyNotes) {
        self.notes = notes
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
                        if moved {
                            document.scrollTo(edge: .top)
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
                page = notes.enter(look: look, scale: scale)
            }
        }
        .onChange(of: notes.notebook) {
            page = notes.enter(look: look, scale: scale)
        }
        .onDisappear {
            if let page {
                notes.leave(page)
            }
            page = nil
        }
        .onChange(of: look) { _, look in page?.restyle(look) }
        .onChange(of: scale) { _, scale in page?.rescale(scale) }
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

/// What the page of My notes lies on, also before it has drawn: its paper, or the desk under a wide page.
public struct NotesGround: View {
    /// The width from which the page of `notes/views/kit` lays its paper on a desk.
    private static let deskFrom: CGFloat = 672

    @Environment(\.theme) private var theme

    public init() {}

    public var body: some View {
        GeometryReader { room in
            room.size.width >= Self.deskFrom ? theme.colors.surface : theme.colors.lifted
        }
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
