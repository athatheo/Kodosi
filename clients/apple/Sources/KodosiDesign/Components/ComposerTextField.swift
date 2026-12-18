#if os(macOS)
    import AppKit
    import SwiftUI

    /// SwiftUI can propose several widths per edit. Measuring must not rewrap or scroll the live editor.
    @MainActor
    public final class ComposerMeasurement {
        private let container = NSTextContainer(size: .zero)

        public convenience init(_ view: NSTextView) {
            self.init(view.textStorage)
        }

        init(_ storage: NSTextStorage?) {
            container.lineFragmentPadding = 0
            let layout = NSLayoutManager()
            layout.backgroundLayoutEnabled = false
            layout.addTextContainer(container)
            storage?.addLayoutManager(layout)
        }

        public func height(width: CGFloat, lineHeight: CGFloat, lines: Int) -> CGFloat {
            let limit = ceil(lineHeight * CGFloat(lines))
            guard let text = container.layoutManager?.textStorage?.string else { return lineHeight }
            if text.utf8.count > 2048 { return limit }
            return min(limit, max(lineHeight, height(width: width, lines: lines)))
        }

        func height(width: CGFloat, lines: Int = 0) -> CGFloat {
            guard let layout = layout(width: width, lines: lines) else { return 0 }
            let bottom = max(layout.usedRect(for: container).maxY, layout.extraLineFragmentRect.maxY)
            return ceil(bottom)
        }

        func lineMiddle(at character: Int, width: CGFloat) -> CGFloat {
            guard let layout = layout(width: width, lines: 0) else { return 0 }
            let glyph = layout.glyphIndexForCharacter(at: character)
            return layout.lineFragmentUsedRect(forGlyphAt: glyph, effectiveRange: nil).midY
        }

        private func layout(width: CGFloat, lines: Int) -> NSLayoutManager? {
            guard let layout = container.layoutManager else { return nil }
            let size = NSSize(width: min(width, .greatestFiniteMagnitude), height: .greatestFiniteMagnitude)
            if container.containerSize != size { container.containerSize = size }
            container.maximumNumberOfLines = lines
            layout.ensureLayout(for: container)
            return layout
        }
    }

    public struct ComposerTextField: NSViewRepresentable {
        public struct FocusRequest: Equatable, Sendable {
            private var sequence: Int
            private(set) var take = true

            public init(_ sequence: Int = 0) {
                self.sequence = sequence
            }

            mutating func request(_ take: Bool) {
                sequence += 1
                self.take = take
            }
        }

        @Environment(\.theme) private var theme
        @Binding public var text: String
        public let placeholder: String
        public let enabled: Bool
        public let maxLines: Int
        public let identifier: String
        public let accessibilityLabelText: String?
        public let isFocused: Bool
        public let focusRequest: FocusRequest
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
            focusRequest: FocusRequest = .init(),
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
                scroll.scheduleLayoutSync(remeasure: true)
                coordinator.updatingFromBinding = false
                coordinator.reportCaret(view, async: true)
            }

            if coordinator.lastFocusRequest != focusRequest || (!enabled && coordinator.viewFocused) {
                coordinator.lastFocusRequest = focusRequest
                if enabled, focusRequest.take {
                    scroll.requestFocusWhenAttached()
                } else {
                    scroll.cancelPendingFocus()
                    DispatchQueue.main.async { [weak coordinator] in
                        guard let coordinator, coordinator.lastFocusRequest == focusRequest,
                              !coordinator.parent.focusRequest.take || !coordinator.parent.enabled else { return }
                        if let window = scroll.window, window.firstResponder === view {
                            window.makeFirstResponder(nil)
                        }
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
            var lastFocusRequest = FocusRequest()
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
                (view.enclosingScrollView as? ComposerScrollView)?.scheduleLayoutSync(remeasure: true)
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
            scrollerStyle = .overlay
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
                if shouldRemeasure {
                    if needsSwiftUIRemeasure() {
                        invalidateIntrinsicContentSize()
                    }
                    textView.scrollRangeToVisible(textView.selectedRange())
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

        private lazy var measurement = ComposerMeasurement(self)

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
            guard frame.height > maxHeight else { return false }
            return super.scrollToVisible(rect)
        }

        func measuredHeight(forWidth width: CGFloat) -> CGFloat {
            measurement.height(width: width, lineHeight: lineHeight, lines: maxLines) + textContainerInset.height * 2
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
