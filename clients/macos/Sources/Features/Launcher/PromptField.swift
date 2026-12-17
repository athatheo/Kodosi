import AppKit
import KodosiDesign
import SwiftUI

struct PromptField: NSViewRepresentable {
    @Environment(\.theme) private var theme
    @Binding var text: String
    let hint: String
    let label: String
    var monospaced = true
    var focus = 0
    let submit: () -> Void

    func makeCoordinator() -> Coordinator {
        Coordinator(self)
    }

    func makeNSView(context: Context) -> PromptScrollView {
        let scroll = PromptScrollView()
        let view = scroll.textView
        view.delegate = context.coordinator
        view.isRichText = false
        view.importsGraphics = false
        view.drawsBackground = false
        view.isHorizontallyResizable = false
        view.isVerticallyResizable = true
        view.minSize = .zero
        view.maxSize = NSSize(width: CGFloat.greatestFiniteMagnitude, height: CGFloat.greatestFiniteMagnitude)
        view.textContainer?.lineFragmentPadding = 0
        view.textContainer?.widthTracksTextView = false
        view.textContainer?.heightTracksTextView = false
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

    func updateNSView(_ scroll: PromptScrollView, context: Context) {
        context.coordinator.parent = self
        let view = scroll.textView
        let replaced = view.string != text
        if replaced {
            view.string = text
            view.setSelectedRange(NSRange(location: text.utf16.count, length: 0))
            context.coordinator.undo.removeAllActions()
        }
        view.monospaced = monospaced
        view.fit(theme)
        view.textColor = NSColor(theme.colors.ink)
        view.selectedTextAttributes = [.backgroundColor: NSColor(theme.colors.accent.opacity(0.32))]
        view.caretColor = NSColor(theme.colors.accent)
        view.insertionPointColor = monospaced ? .clear : NSColor(theme.colors.accent)
        view.hintColor = NSColor(theme.colors.inkFaint)
        view.inverseColor = NSColor(theme.colors.terminal)
        view.blinks = theme.motion.loops
        view.hint = hint
        view.setAccessibilityLabel(label)
        view.setAccessibilityPlaceholderValue(hint)
        scroll.scheduleSizeSync(reveal: replaced)
        if context.coordinator.focus != focus {
            context.coordinator.focus = focus
            DispatchQueue.main.async { scroll.window?.makeFirstResponder(view) }
        }
    }

    func sizeThatFits(_ proposal: ProposedViewSize, nsView scroll: PromptScrollView, context _: Context) -> CGSize? {
        let width = max(40, proposal.width ?? 260)
        return CGSize(width: width, height: scroll.textView.height(forWidth: width))
    }

    final class Coordinator: NSObject, NSTextViewDelegate {
        var parent: PromptField
        var focus = 0
        /// Undo through the window's undo manager after this text view is freed crashes the app.
        let undo = UndoManager()

        init(_ parent: PromptField) {
            self.parent = parent
        }

        func undoManager(for _: NSTextView) -> UndoManager? {
            undo
        }

        func textView(_ view: NSTextView, shouldChangeTextIn range: NSRange, replacementString text: String?) -> Bool {
            guard let text else { return true }
            if parent.monospaced {
                guard text.contains(/[\v\t]/) else { return true }
                view.breakUndoCoalescing()
                view.insertText(text.replacing(/[\v\t]+/, with: " "), replacementRange: range)
                return false
            }
            guard text.contains(where: { $0 == "\r" || $0 == "\t" || $0 == "\u{000B}" || $0 == "\u{000C}" || $0 == "\u{0085}" || $0 == "\u{2028}" || $0 == "\u{2029}" }) else {
                return true
            }
            let clean = text
                .replacing("\r\n", with: "\n")
                .replacing(/[\r\u{000B}\u{000C}\u{0085}\u{2028}\u{2029}]/, with: "\n")
                .replacing(/\t+/, with: " ")
            view.breakUndoCoalescing()
            view.insertText(clean, replacementRange: range)
            return false
        }

        func textDidChange(_ notification: Notification) {
            guard let view = notification.object as? PromptTextView else { return }
            parent.text = view.string
            view.wake()
            (view.enclosingScrollView as? PromptScrollView)?.scheduleSizeSync(reveal: true)
        }

        func textView(_ view: NSTextView, doCommandBy selector: Selector) -> Bool {
            switch selector {
            case #selector(NSResponder.insertNewline(_:)), #selector(NSResponder.insertNewlineIgnoringFieldEditor(_:)):
                if !parent.monospaced,
                   NSApp.currentEvent?.modifierFlags.contains(.shift) == true ||
                   NSApp.currentEvent?.modifierFlags.contains(.option) == true
                {
                    view.insertNewlineIgnoringFieldEditor(nil)
                } else {
                    parent.submit()
                }
            case #selector(NSResponder.insertTab(_:)):
                view.window?.selectNextKeyView(nil)
            case #selector(NSResponder.insertBacktab(_:)):
                view.window?.selectPreviousKeyView(nil)
            case #selector(NSResponder.cancelOperation(_:)):
                guard !view.string.isEmpty else { return false }
                view.insertText("", replacementRange: NSRange(location: 0, length: (view.string as NSString).length))
            default:
                return false
            }
            return true
        }
    }
}

final class PromptScrollView: NSScrollView {
    let textView = PromptTextView(usingTextLayoutManager: false)
    private var pendingSizeSync = false
    private var revealSelection = false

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

    override func layout() {
        super.layout()
        guard contentSize.width > 0 else { return }
        if abs(textView.frame.width - contentSize.width) > 0.5 || textView.frame.height < contentSize.height {
            scheduleSizeSync()
        }
    }

    func scheduleSizeSync(reveal: Bool = false) {
        if reveal { revealSelection = true }
        guard !pendingSizeSync else { return }
        pendingSizeSync = true
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            pendingSizeSync = false
            syncDocumentSize()
            if revealSelection {
                revealSelection = false
                textView.scrollRangeToVisible(textView.selectedRange())
            }
        }
    }

    func syncDocumentSize() {
        if scrollerStyle != .overlay { scrollerStyle = .overlay }
        let width = contentSize.width
        guard width > 0 else { return }
        // Only the viewport is capped. AppKit owns the full height of the scrollable document.
        if abs(textView.frame.width - width) > 0.5 || textView.frame.height < contentSize.height {
            textView.setFrameSize(NSSize(width: width, height: max(textView.frame.height, contentSize.height)))
        }
    }
}

final class PromptTextView: NSTextView {
    static let rowHeight: CGFloat = 24
    private lazy var measurement = ComposerMeasurement(self)
    private var maxLines: Int { monospaced ? 5 : 9 }

    static func font(_ theme: AppTheme, monospaced: Bool = true) -> NSFont {
        if monospaced {
            return NSFont.monospacedSystemFont(ofSize: theme.scaled(13), weight: .medium)
        }
        return KodosiFont.native(theme.appFont, size: theme.scaled(14), weight: .regular)
    }

    var monospaced = true
    private(set) var promptFont = PromptTextView.font(.dark)

    func fit(_ theme: AppTheme) {
        let fitted = Self.font(theme, monospaced: monospaced)
        let line = layoutManager?.defaultLineHeight(for: fitted) ?? fitted.pointSize
        let inset = NSSize(width: 0, height: max(0, (theme.scaled(Self.rowHeight) - line) / 2))
        guard fitted != promptFont || inset != textContainerInset else { return }
        promptFont = fitted
        font = fitted
        typingAttributes = [.font: fitted, .foregroundColor: NSColor(theme.colors.ink)]
        textContainerInset = inset
        needsDisplay = true
    }

    var caretColor = NSColor.systemOrange
    var hintColor = NSColor.secondaryLabelColor
    var inverseColor = NSColor.textBackgroundColor
    var blinks = true {
        didSet {
            if blinks != oldValue {
                wake()
            }
        }
    }

    var hint = "" {
        didSet {
            if hint != oldValue {
                needsDisplay = true
            }
        }
    }

    private var lit = true
    private var blinking: Task<Void, Never>?

    private var cell: CGSize {
        CGSize(width: ("M" as NSString).size(withAttributes: [.font: promptFont]).width,
               height: layoutManager?.defaultLineHeight(for: promptFont) ?? 17)
    }

    override func scrollToVisible(_ rect: NSRect) -> Bool {
        guard frame.height > ceil(cell.height * CGFloat(maxLines)) + textContainerInset.height * 2 else { return false }
        return super.scrollToVisible(rect)
    }

    private var focused: Bool {
        window?.firstResponder === self
    }

    private func containerWidth(for width: CGFloat) -> CGFloat {
        let reserve = monospaced ? cell.width : 0
        return max(cell.width, width - reserve)
    }

    func height(forWidth width: CGFloat) -> CGFloat {
        measurement.height(width: containerWidth(for: width), lineHeight: cell.height, lines: maxLines) + textContainerInset.height * 2
    }

    override func setFrameSize(_ size: NSSize) {
        super.setFrameSize(size)
        let width = containerWidth(for: size.width)
        if let textContainer, abs(textContainer.containerSize.width - width) > 0.5 {
            textContainer.containerSize = NSSize(width: width, height: .greatestFiniteMagnitude)
        }
    }

    func wake() {
        lit = true
        needsDisplay = true
        blinking?.cancel()
        guard monospaced, blinks, focused else { return }
        blinking = Task { [weak self] in
            try? await Task.sleep(for: .milliseconds(1100))
            while !Task.isCancelled, let self {
                lit.toggle()
                needsDisplay = true
                try? await Task.sleep(for: .milliseconds(lit ? 560 : 440))
            }
        }
    }

    override func becomeFirstResponder() -> Bool {
        let accepted = super.becomeFirstResponder()
        wake()
        return accepted
    }

    override func resignFirstResponder() -> Bool {
        let resigned = super.resignFirstResponder()
        blinking?.cancel()
        needsDisplay = true
        return resigned
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window == nil {
            blinking?.cancel()
        }
    }

    override func setSelectedRanges(_ ranges: [NSValue], affinity: NSSelectionAffinity, stillSelecting: Bool) {
        super.setSelectedRanges(ranges, affinity: affinity, stillSelecting: stillSelecting)
        wake()
    }

    override func draw(_ dirtyRect: NSRect) {
        super.draw(dirtyRect)
        let origin = textContainerOrigin
        if string.isEmpty, !hint.isEmpty {
            (hint as NSString).draw(at: origin, withAttributes: [.font: promptFont, .foregroundColor: hintColor])
        }
        guard monospaced, selectedRange().length == 0 else { return }
        let caret = caretRect().offsetBy(dx: origin.x, dy: origin.y)
        let block = NSBezierPath(roundedRect: caret.insetBy(dx: 0.5, dy: 1), xRadius: 1.5, yRadius: 1.5)
        guard focused else {
            caretColor.withAlphaComponent(0.85).setStroke()
            let outline = NSBezierPath(roundedRect: caret.insetBy(dx: 1.25, dy: 1.75), xRadius: 1.5, yRadius: 1.5)
            outline.lineWidth = 1.5
            outline.stroke()
            return
        }
        guard lit else { return }
        caretColor.setFill()
        block.fill()
        let text = string as NSString
        let location = selectedRange().location
        let under = location < text.length ? text.substring(with: text.rangeOfComposedCharacterSequence(at: location))
            : string.isEmpty ? hint.first.map(String.init) ?? "" : ""
        (under as NSString).draw(at: caret.origin, withAttributes: [.font: promptFont, .foregroundColor: inverseColor])
    }

    private func caretRect() -> NSRect {
        let cell = cell
        guard let layoutManager, let textContainer, layoutManager.numberOfGlyphs > 0 else {
            return NSRect(origin: .zero, size: cell)
        }
        let location = selectedRange().location
        if location < (string as NSString).length {
            let glyph = layoutManager.glyphIndexForCharacter(at: location)
            let bounds = layoutManager.boundingRect(forGlyphRange: NSRange(location: glyph, length: 1), in: textContainer)
            return NSRect(x: bounds.minX, y: bounds.minY, width: cell.width, height: bounds.height)
        }
        let last = layoutManager.numberOfGlyphs - 1
        let line = layoutManager.lineFragmentRect(forGlyphAt: last, effectiveRange: nil)
        let bounds = layoutManager.boundingRect(forGlyphRange: NSRange(location: last, length: 1), in: textContainer)
        return NSRect(x: bounds.maxX, y: line.minY, width: cell.width, height: line.height)
    }
}
