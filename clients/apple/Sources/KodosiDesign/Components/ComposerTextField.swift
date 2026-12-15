#if os(macOS)
    import AppKit
    import SwiftUI

    public struct ComposerTextField: NSViewRepresentable {
        @Environment(\.theme) private var theme
        @Binding public var text: String
        public let placeholder: String
        public let enabled: Bool
        public let maxLines: Int
        public let identifier: String
        public let accessibilityLabelText: String?
        public let isFocused: Bool
        public let focusRequest: Int
        public let blurRequest: Int
        public let caretRequest: (utf16: Int, token: Int)?
        public let onFocusChange: (Bool) -> Void
        public let onCaretChange: (Int?) -> Void
        public let onSubmit: () -> Void
        public let onTab: () -> Bool
        public let onMove: (Int) -> Bool
        public let onEscape: () -> Bool

        public init(
            text: Binding<String>,
            placeholder: String,
            enabled: Bool = true,
            maxLines: Int = 8,
            identifier: String,
            accessibilityLabel: String? = nil,
            isFocused: Bool = false,
            focusRequest: Int = 0,
            blurRequest: Int = 0,
            caretRequest: (utf16: Int, token: Int)? = nil,
            onFocusChange: @escaping (Bool) -> Void = { _ in },
            onCaretChange: @escaping (Int?) -> Void = { _ in },
            onSubmit: @escaping () -> Void,
            onTab: @escaping () -> Bool = { false },
            onMove: @escaping (Int) -> Bool = { _ in false },
            onEscape: @escaping () -> Bool = { false },
        ) {
            _text = text
            self.placeholder = placeholder
            self.enabled = enabled
            self.maxLines = maxLines
            self.identifier = identifier
            accessibilityLabelText = accessibilityLabel
            self.isFocused = isFocused
            self.focusRequest = focusRequest
            self.blurRequest = blurRequest
            self.caretRequest = caretRequest
            self.onFocusChange = onFocusChange
            self.onCaretChange = onCaretChange
            self.onSubmit = onSubmit
            self.onTab = onTab
            self.onMove = onMove
            self.onEscape = onEscape
        }

        public func makeCoordinator() -> Coordinator {
            Coordinator(self)
        }

        public func makeNSView(context: Context) -> ComposerScrollView {
            let scroll = ComposerScrollView()
            let view = scroll.textView
            view.delegate = context.coordinator
            view.onFocusChange = { [weak coordinator = context.coordinator] focused in
                coordinator?.focusChanged(focused)
            }
            view.isRichText = false
            view.importsGraphics = false
            view.drawsBackground = false
            view.isHorizontallyResizable = false
            view.isVerticallyResizable = true
            view.minSize = .zero
            view.maxSize = NSSize(width: CGFloat.greatestFiniteMagnitude, height: CGFloat.greatestFiniteMagnitude)
            view.textContainer?.lineFragmentPadding = 0
            view.textContainer?.widthTracksTextView = true
            view.textContainer?.heightTracksTextView = false
            view.layoutManager?.allowsNonContiguousLayout = true
            view.allowsUndo = true
            view.isAutomaticQuoteSubstitutionEnabled = false
            view.isAutomaticDashSubstitutionEnabled = false
            view.isAutomaticTextReplacementEnabled = false
            view.isAutomaticSpellingCorrectionEnabled = false
            view.isContinuousSpellCheckingEnabled = false
            view.isGrammarCheckingEnabled = false
            view.smartInsertDeleteEnabled = false
            return scroll
        }

        public func updateNSView(_ scroll: ComposerScrollView, context: Context) {
            let coordinator = context.coordinator
            coordinator.parent = self
            let view = scroll.textView
            view.maxLines = maxLines
            view.fit(theme)
            view.textColor = NSColor(enabled ? theme.colors.ink : theme.colors.inkFaint)
            view.insertionPointColor = NSColor(theme.colors.accent)
            view.selectedTextAttributes = [.backgroundColor: NSColor(theme.colors.accent.opacity(0.32))]
            view.placeholderColor = NSColor(theme.colors.inkFaint)
            view.placeholder = placeholder
            view.isEditable = enabled
            view.isSelectable = enabled
            view.setAccessibilityIdentifier(identifier)
            view.setAccessibilityLabel(accessibilityLabelText ?? placeholder)
            view.setAccessibilityPlaceholderValue(placeholder)

            coordinator.applyDraft(to: view)

            if let caretRequest, coordinator.lastCaretToken != caretRequest.token {
                coordinator.lastCaretToken = caretRequest.token
                let clamped = max(0, min(caretRequest.utf16, (view.string as NSString).length))
                coordinator.updatingFromBinding = true
                view.setSelectedRange(NSRange(location: clamped, length: 0))
                view.scrollRangeToVisible(NSRange(location: clamped, length: 0))
                coordinator.updatingFromBinding = false
                coordinator.reportCaret(view, async: true)
            }

            if coordinator.lastFocusRequest != focusRequest {
                coordinator.lastFocusRequest = focusRequest
                if enabled {
                    scroll.requestFocusWhenAttached()
                }
            }
            if coordinator.lastBlurRequest != blurRequest || (!enabled && coordinator.viewFocused) {
                coordinator.lastBlurRequest = blurRequest
                scroll.cancelPendingFocus()
                DispatchQueue.main.async {
                    if let window = scroll.window, window.firstResponder === view {
                        window.makeFirstResponder(nil)
                    }
                }
            }
            scroll.scheduleLayoutSync(remeasure: false)
        }

        public func sizeThatFits(_ proposal: ProposedViewSize, nsView scroll: ComposerScrollView, context _: Context) -> CGSize? {
            let width = max(40, proposal.width ?? 260)
            let view = scroll.textView
            let height = view.measuredHeight(forWidth: width)
            return CGSize(width: width, height: height)
        }

        @MainActor
        public final class Coordinator: NSObject, NSTextViewDelegate {
            var parent: ComposerTextField
            var updatingFromView = false
            var updatingFromBinding = false
            var viewFocused = false
            var lastFocusRequest = 0
            var lastBlurRequest = 0
            var lastCaretToken = -1
            private var lastReportedCaret: Int? = -1
            /// Dedicated undo manager avoids crashes if AppKit's window undo stack outlives this view.
            let undo = UndoManager()

            init(_ parent: ComposerTextField) {
                self.parent = parent
            }

            public func undoManager(for _: NSTextView) -> UndoManager? {
                undo
            }

            func applyDraft(to view: NSTextView) {
                let text = parent.text
                guard !updatingFromView, view.string != text else { return }
                updatingFromBinding = true
                view.string = text
                if text.isEmpty {
                    undo.removeAllActions()
                }
                view.setSelectedRange(NSRange(location: text.utf16.count, length: 0))
                updatingFromBinding = false
                view.needsDisplay = true
                (view.enclosingScrollView as? ComposerScrollView)?.scheduleLayoutSync(remeasure: true)
            }

            func focusChanged(_ focused: Bool) {
                viewFocused = focused
                DispatchQueue.main.async { [weak self] in
                    guard let self, viewFocused == focused, parent.isFocused != focused else { return }
                    parent.onFocusChange(focused)
                }
            }

            func reportCaret(_ view: NSTextView, async: Bool = false) {
                let range = view.selectedRange()
                let caret: Int? = range.length == 0 ? range.location : nil
                guard caret != lastReportedCaret else { return }
                lastReportedCaret = caret
                if async {
                    DispatchQueue.main.async { [weak self] in
                        self?.parent.onCaretChange(caret)
                    }
                } else {
                    parent.onCaretChange(caret)
                }
            }

            public func textView(_ view: NSTextView, shouldChangeTextIn range: NSRange, replacementString text: String?) -> Bool {
                guard let text, text.contains(where: { $0 == "\r" || $0 == "\u{000B}" || $0 == "\u{000C}" || $0 == "\u{0085}" || $0 == "\u{2028}" || $0 == "\u{2029}" }) else {
                    return true
                }
                let clean = text
                    .replacing("\r\n", with: "\n")
                    .replacing(/[\r\u{000B}\u{000C}\u{0085}\u{2028}\u{2029}]/, with: "\n")
                view.breakUndoCoalescing()
                view.insertText(clean, replacementRange: range)
                return false
            }

            public func textDidChange(_ notification: Notification) {
                guard !updatingFromBinding, let view = notification.object as? ComposerTextView else { return }
                updatingFromView = true
                parent.text = view.string
                updatingFromView = false
                reportCaret(view)
                view.needsDisplay = true
                if let scroll = view.enclosingScrollView as? ComposerScrollView {
                    scroll.syncDocumentWidth()
                    if scroll.needsSwiftUIRemeasure() {
                        scroll.invalidateIntrinsicContentSize()
                    }
                }
                DispatchQueue.main.async {
                    view.scrollRangeToVisible(view.selectedRange())
                }
            }

            public func textViewDidChangeSelection(_ notification: Notification) {
                guard !updatingFromBinding, let view = notification.object as? NSTextView else { return }
                reportCaret(view)
            }

            public func textView(_ view: NSTextView, doCommandBy selector: Selector) -> Bool {
                switch selector {
                case #selector(NSResponder.insertNewline(_:)), #selector(NSResponder.insertNewlineIgnoringFieldEditor(_:)):
                    let modifiers = NSApp.currentEvent?.modifierFlags ?? []
                    if modifiers.contains(.shift) || modifiers.contains(.option) {
                        view.insertNewlineIgnoringFieldEditor(nil)
                    } else {
                        parent.onSubmit()
                        // AppKit can deliver the next key before SwiftUI applies a cleared draft.
                        applyDraft(to: view)
                    }
                    return true
                case #selector(NSResponder.insertTab(_:)):
                    return parent.onTab()
                case #selector(NSResponder.moveUp(_:)):
                    return parent.onMove(-1)
                case #selector(NSResponder.moveDown(_:)):
                    return parent.onMove(1)
                case #selector(NSResponder.cancelOperation(_:)):
                    return parent.onEscape()
                default:
                    return false
                }
            }
        }
    }

    public final class ComposerScrollView: NSScrollView {
        let textView = ComposerTextView(usingTextLayoutManager: false)
        private var lastMeasuredHeight: CGFloat = 0
        private var pendingWidthSync = false
        private var pendingRemeasure = false
        private var pendingFocus = false

        override init(frame frameRect: NSRect) {
            super.init(frame: frameRect)
            drawsBackground = false
            borderType = .noBorder
            hasHorizontalScroller = false
            hasVerticalScroller = true
            autohidesScrollers = true
            textView.autoresizingMask = [.width]
            documentView = textView
        }

        @available(*, unavailable)
        required init?(coder _: NSCoder) {
            fatalError("init(coder:) has not been implemented")
        }

        override public func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            if pendingFocus, window != nil {
                applyPendingFocus()
            }
        }

        func requestFocusWhenAttached() {
            pendingFocus = true
            if window != nil {
                applyPendingFocus()
            }
        }

        func cancelPendingFocus() {
            pendingFocus = false
        }

        private func applyPendingFocus() {
            DispatchQueue.main.async { [weak self] in
                guard let self, pendingFocus, textView.isEditable, let window else { return }
                pendingFocus = false
                if window.firstResponder !== textView {
                    window.makeFirstResponder(textView)
                }
            }
        }

        func scheduleLayoutSync(remeasure: Bool) {
            if remeasure {
                pendingRemeasure = true
            }
            guard !pendingWidthSync else { return }
            pendingWidthSync = true
            DispatchQueue.main.async { [weak self] in
                guard let self else { return }
                let shouldRemeasure = pendingRemeasure
                pendingWidthSync = false
                pendingRemeasure = false
                syncDocumentWidth()
                if shouldRemeasure, needsSwiftUIRemeasure() {
                    invalidateIntrinsicContentSize()
                }
            }
        }

        override public func layout() {
            super.layout()
            let width = contentSize.width
            guard width > 0 else { return }
            let needsResize = abs(textView.frame.width - width) > 0.5
                || textView.frame.height < contentSize.height
                || (textView.textContainer.map { abs($0.containerSize.width - width) > 0.5 } ?? false)
            if needsResize {
                scheduleLayoutSync(remeasure: false)
            }
        }

        func needsSwiftUIRemeasure() -> Bool {
            let width = max(40, contentSize.width)
            let next = textView.measuredHeight(forWidth: width)
            if abs(next - lastMeasuredHeight) > 0.5 {
                lastMeasuredHeight = next
                return true
            }
            return false
        }

        func syncDocumentWidth() {
            // AppKit can restore legacy scrollers on attachment, narrowing a line as it wraps.
            if scrollerStyle != .overlay {
                scrollerStyle = .overlay
            }
            let width = contentSize.width
            guard width > 0 else { return }
            if abs(textView.frame.width - width) > 0.5 || textView.frame.height < contentSize.height {
                let height = max(textView.frame.height, contentSize.height)
                textView.frame = NSRect(origin: .zero, size: NSSize(width: width, height: height))
            }
            if let container = textView.textContainer, abs(container.containerSize.width - width) > 0.5 {
                container.containerSize = NSSize(width: width, height: .greatestFiniteMagnitude)
            }
        }
    }

    public final class ComposerTextView: NSTextView {
        var maxLines = 8
        var onFocusChange: ((Bool) -> Void)?
        var placeholder = "" {
            didSet {
                if placeholder != oldValue {
                    needsDisplay = true
                }
            }
        }

        var placeholderColor = NSColor.secondaryLabelColor {
            didSet {
                if placeholderColor != oldValue {
                    needsDisplay = true
                }
            }
        }

        private var fittedFont: NSFont?
        private var lineHeight: CGFloat = 18

        /// SwiftUI probes multiple widths, including infinity. Resizing the live container
        /// to answer those probes rewraps the editor and scrolls its caret on every key.
        private lazy var measuringContainer: NSTextContainer = {
            let container = NSTextContainer(size: .zero)
            container.lineFragmentPadding = 0
            let layout = NSLayoutManager()
            layout.backgroundLayoutEnabled = false
            layout.addTextContainer(container)
            textStorage?.addLayoutManager(layout)
            return container
        }()

        func fit(_ theme: AppTheme) {
            let next = KodosiFont.native(theme.appFont, size: theme.scaled(14), weight: .regular)
            guard next != fittedFont else { return }
            fittedFont = next
            font = next
            lineHeight = max(16, ceil(layoutManager?.defaultLineHeight(for: next) ?? next.pointSize * 1.3))
            typingAttributes = [.font: next, .foregroundColor: NSColor(theme.colors.ink)]
            needsDisplay = true
        }

        var maxHeight: CGFloat {
            ceil(lineHeight * CGFloat(maxLines)) + textContainerInset.height * 2
        }

        override public func scrollToVisible(_ rect: NSRect) -> Bool {
            // AppKit scrolls the insertion point before SwiftUI has grown the field by a line.
            guard frame.height > maxHeight else { return false }
            return super.scrollToVisible(rect)
        }

        /// Fast O(1) check avoiding full TextKit layout when a huge paste already fills the max box height.
        var isCappedByLength: Bool {
            let utf8 = string.utf8
            if utf8.count > 2048 {
                return true
            }
            var lines = 1
            for byte in utf8 {
                if byte == 0x0A {
                    lines += 1
                    if lines >= maxLines {
                        return true
                    }
                }
            }
            return false
        }

        func measuredHeight(forWidth width: CGFloat) -> CGFloat {
            if isCappedByLength {
                return maxHeight
            }
            return min(exactHeight(forWidth: width), maxHeight)
        }

        func exactHeight(forWidth width: CGFloat) -> CGFloat {
            let inset = textContainerInset.height * 2
            let container = measuringContainer
            guard let layout = container.layoutManager else { return lineHeight + inset }
            container.containerSize = NSSize(width: min(width, .greatestFiniteMagnitude), height: .greatestFiniteMagnitude)
            layout.ensureLayout(for: container)
            return max(lineHeight, ceil(layout.usedRect(for: container).height)) + inset
        }

        override public func becomeFirstResponder() -> Bool {
            let ok = super.becomeFirstResponder()
            if ok {
                onFocusChange?(true)
            }
            return ok
        }

        override public func resignFirstResponder() -> Bool {
            let ok = super.resignFirstResponder()
            if ok {
                onFocusChange?(false)
            }
            return ok
        }

        override public func draw(_ dirtyRect: NSRect) {
            super.draw(dirtyRect)
            if string.isEmpty, !placeholder.isEmpty {
                let origin = textContainerOrigin
                let font = fittedFont ?? font ?? NSFont.systemFont(ofSize: 14)
                (placeholder as NSString).draw(at: origin, withAttributes: [.font: font, .foregroundColor: placeholderColor])
            }
        }
    }
#endif
