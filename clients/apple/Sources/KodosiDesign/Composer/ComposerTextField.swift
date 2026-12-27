#if os(macOS)
    import AppKit
    import KodosiBridge
    import SwiftUI

    public struct ComposerTextField: NSViewRepresentable {
        public enum Style: Equatable {
            case message, prompt, command
        }

        public static let launcherRowHeight: CGFloat = 24

        public static func commandFont(_ theme: AppTheme) -> NSFont {
            .monospacedSystemFont(ofSize: theme.scaled(13), weight: .medium)
        }

        public struct FocusRequest: Equatable, Sendable {
            private var sequence: Int
            private(set) var take = true

            public init(_ sequence: Int = 0) {
                self.sequence = sequence
            }

            public mutating func request(_ take: Bool) {
                sequence += 1
                self.take = take
            }
        }

        @Environment(\.theme) private var theme
        @Environment(\.chatDraft) private var chat
        @Binding private var text: String
        private let style: Style
        private let placeholder: String
        private let enabled: Bool
        private let maxLines: Int
        private let identifier: String
        private let accessibilityLabelText: String?
        private let isFocused: Bool
        private let focusRequest: FocusRequest
        private let caretRequest: (utf16: Int, token: Int)?
        private let onFocusChange: (Bool) -> Void
        private let onCaretChange: (Int?) -> Void
        private let onSubmit: () -> Void
        private let onTab: () -> Bool
        private let onMove: (Int) -> Bool
        private let onEscape: () -> Bool

        public init(
            text: Binding<String>,
            placeholder: String,
            style: Style = .message,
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
            self.style = style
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
            view.textContainer?.widthTracksTextView = style != .command
            view.textContainer?.heightTracksTextView = false
            view.layoutManager?.allowsNonContiguousLayout = style == .message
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
            view.fit(theme, style: style, maxLines: maxLines)
            view.textColor = NSColor(enabled ? theme.colors.ink : theme.colors.inkFaint)
            view.selectedTextAttributes = [.backgroundColor: NSColor(theme.colors.accent.opacity(0.32))]
            view.placeholderColor = NSColor(theme.colors.inkFaint)
            view.placeholder = placeholder
            let usable = enabled && context.environment.isEnabled
            // A click can select an inactive chat. Only the active chat accepts input.
            let editable = usable && (style != .message || context.environment.chatInUse)
            let closes = view.isEditable && !editable
            view.isEditable = editable
            view.isSelectable = usable
            view.attachments = style == .message && usable && context.environment.onScreen ? context.environment.composerAttachments : nil
            view.chat = style == .message ? chat : nil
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

            let takesKeys = context.environment.takesKeys
            // A new field asks by itself, so it does not get the keyboard while the person writes somewhere else.
            if coordinator.lastFocusRequest == nil {
                coordinator.lastFocusRequest = takesKeys ? FocusRequest() : focusRequest
            }
            // A sheet over the start page takes the keyboard from the launcher for as long as it is open.
            if closes, coordinator.viewFocused {
                coordinator.closedWithKeys = style != .message
            } else if editable, coordinator.closedWithKeys {
                coordinator.closedWithKeys = false
                if takesKeys { scroll.requestFocusWhenAttached() }
            }
            if !editable { scroll.cancelPendingFocus() }
            if coordinator.lastFocusRequest != focusRequest || (closes && coordinator.viewFocused) {
                coordinator.lastFocusRequest = focusRequest
                if editable, focusRequest.take {
                    scroll.requestFocusWhenAttached()
                } else {
                    scroll.cancelPendingFocus()
                    DispatchQueue.main.async { [weak coordinator] in
                        guard let coordinator, coordinator.lastFocusRequest == focusRequest,
                              !coordinator.parent.focusRequest.take || !view.isEditable else { return }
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
            let natural = view.measuredHeight(forWidth: width)
            let height = style == .message ? min(natural, max(view.minimumHeight, proposal.height ?? natural)) : natural
            return CGSize(width: width, height: height)
        }

        @MainActor
        public final class Coordinator: NSObject, NSTextViewDelegate {
            var parent: ComposerTextField
            var updatingFromView = false
            var updatingFromBinding = false
            var viewFocused = false
            var closedWithKeys = false
            var lastFocusRequest: FocusRequest?
            var lastCaretToken = -1
            private var target: ChatTarget?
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
                guard !updatingFromView else { return }
                let text = parent.text
                let next = parent.style == .message ? parent.chat?.replyTarget : nil
                guard view.string != text || target != next else { return }
                // Undo restores text only from this draft.
                target = next
                view.breakUndoCoalescing()
                undo.removeAllActions()
                guard view.string != text else { return }
                updatingFromBinding = true
                view.string = text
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
                guard let text, text.unicodeScalars.contains(where: { $0 == "\t" || CharacterSet.newlines.contains($0) }) else { return true }
                let clean: String
                if parent.style == .command {
                    clean = text.replacing(/[\v\t]+/, with: " ")
                } else {
                    let words = text.replacing(/\r\n|[\r\u{000B}\u{000C}\u{0085}\u{2028}\u{2029}]/, with: "\n")
                    clean = parent.style == .prompt ? words.replacing(/\t+/, with: " ") : words
                }
                guard text != clean else { return true }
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
                view.wakeCaret()
                (view.enclosingScrollView as? ComposerScrollView)?.scheduleLayoutSync(remeasure: true)
            }

            public func textViewDidChangeSelection(_ notification: Notification) {
                guard !updatingFromBinding, let view = notification.object as? NSTextView else { return }
                reportCaret(view)
            }

            public func textView(_ view: NSTextView, doCommandBy selector: Selector) -> Bool {
                switch selector {
                case #selector(NSResponder.insertNewline(_:)), #selector(NSResponder.insertNewlineIgnoringFieldEditor(_:)):
                    guard let view = view as? ComposerTextView, view.ownsKeyboard else { return true }
                    let modifiers = view.keyModifiers
                    if parent.style != .command, modifiers.contains(.shift) || modifiers.contains(.option) {
                        view.insertNewlineIgnoringFieldEditor(nil)
                    } else {
                        parent.onSubmit()
                        // AppKit can deliver the next key before SwiftUI applies a cleared draft.
                        applyDraft(to: view)
                    }
                    return true
                case #selector(NSResponder.insertTab(_:)):
                    if parent.style == .message { return parent.onTab() }
                    view.window?.selectNextKeyView(nil)
                    return true
                case #selector(NSResponder.insertBacktab(_:)) where parent.style != .message:
                    view.window?.selectPreviousKeyView(nil)
                    return true
                case #selector(NSResponder.moveUp(_:)):
                    return parent.onMove(-1)
                case #selector(NSResponder.moveDown(_:)):
                    return parent.onMove(1)
                case #selector(NSResponder.cancelOperation(_:)):
                    if parent.style == .message { return parent.onEscape() }
                    guard !view.string.isEmpty else { return false }
                    view.insertText("", replacementRange: NSRange(location: 0, length: view.string.utf16.count))
                    return true
                default:
                    return false
                }
            }
        }
    }
#endif
