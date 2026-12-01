#if os(macOS)
    import AppKit
#endif
import SwiftUI
import WebKit

/// Shows the page of My notes with nothing behind it. The host puts there what the frame asks for:
/// the app for `desk`, the paper of a sheet for `fill`.
public struct NotesView: View {
    @Environment(\.theme) private var theme
    @Environment(\.self) private var environment
    #if os(iOS)
        @ScaledMetric(relativeTo: .body) private var textSize: CGFloat = 100
        @State private var document = ScrollPosition(edge: .top)
    #endif
    let notes: MyNotes
    @State private var page: NotesPage?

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
                    // The page keeps clear of the keyboard and scrolls inside itself. WebKit also moves the
                    // whole page up to bring the caret above the keyboard, which hides the top of the page.
                    .webViewScrollPosition($document)
                    .webViewOnScrollGeometryChange(for: Bool.self, of: { $0.contentOffset.y > -$0.contentInsets.top }, action: { _, moved in
                        if moved {
                            document.scrollTo(edge: .top)
                        }
                    })
                #endif
            }
        }
        .onAppear {
            if page == nil {
                page = notes.enter(look: look, scale: scale)
            }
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

    private var look: [String: String] {
        theme.look(in: environment)
    }

    /// The person's text size, as the app's own text follows it.
    private var scale: Double {
        #if os(iOS)
            Double(textSize) / 100
        #else
            Double(theme.textScale)
        #endif
    }
}

/// The page of My notes over the app, which dims behind it. A press beside the page lowers it: the
/// page hears it once it has started, and the dim until then.
public struct NotesDesk: View {
    @Environment(\.theme) private var theme
    let notes: MyNotes
    @State private var dimmed = false

    public init(notes: MyNotes) {
        self.notes = notes
    }

    public var body: some View {
        ZStack {
            theme.dim
                .opacity(dimmed ? 1 : 0)
                .ignoresSafeArea()
                .contentShape(Rectangle())
                .onTapGesture { notes.lower() }
                .allowsHitTesting(notes.raised)
                .accessibilityHidden(true)
            NotesView(notes: notes)
        }
        .accessibilityAction(.escape) { notes.lower() }
        .onChange(of: notes.raised, initial: true) { _, raised in
            withAnimation(theme.motion.fade) { dimmed = raised }
        }
    }
}

#if os(macOS)
    /// Gives the keyboard to the page while it takes input, and gives it back to what had it before
    /// when the page goes down.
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
            private weak var before: NSView?
            private var caret: [NSValue] = []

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

            /// The web view of the page comes into the window in the same pass as this view.
            private func settleSoon() {
                Task { [weak self] in
                    await Task.yield()
                    self?.settle()
                }
            }

            private func settle() {
                guard let window, let page = window.contentView?.notesWebView else { return }
                if given {
                    remember(window.firstResponder, besides: page)
                    window.makeFirstResponder(page)
                } else if (window.firstResponder as? NSView)?.isDescendant(of: page) == true {
                    giveBack(in: window)
                }
            }

            /// A text field types through an editor that the window lends to whichever field has the
            /// keyboard, so the field itself is remembered, with its caret.
            private func remember(_ holder: NSResponder?, besides page: NSView) {
                guard let holder = holder as? NSView, !holder.isDescendant(of: page) else { return }
                if let editor = holder as? NSTextView, editor.isFieldEditor, let field = editor.delegate as? NSTextField {
                    before = field
                    caret = editor.selectedRanges
                } else {
                    before = holder
                    caret = []
                }
            }

            private func giveBack(in window: NSWindow) {
                let before = before
                self.before = nil
                guard let before, before.window === window, !before.isHiddenOrHasHiddenAncestor,
                      window.makeFirstResponder(before)
                else {
                    window.makeFirstResponder(nil)
                    return
                }
                if !caret.isEmpty, let editor = (before as? NSTextField)?.currentEditor() as? NSTextView {
                    editor.selectedRanges = caret
                }
            }
        }
    }
#endif
