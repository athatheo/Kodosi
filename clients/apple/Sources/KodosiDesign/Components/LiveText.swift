import KodosiBridge
import QuartzCore
import SwiftUI
#if os(macOS)
    import AppKit

    typealias LiveTone = NSColor
    typealias LivePlatformView = NSView
#else
    import UIKit

    typealias LiveTone = UIColor
    typealias LivePlatformView = UIView
#endif

enum LiveLook: Hashable {
    case body(quoted: Bool)
    case heading(Int)
    case code
    case thought
}

enum LivePart: Hashable {
    case block(Int)
    case lines
}

/// The words of a `LiveReading` that still grow, drawn by TextKit. SwiftUI sets all of a `Text` again
/// for each change and lays out the window around it; TextKit sets only the paragraph that changed,
/// and SwiftUI hears of it only when the text needs another height.
struct LiveText: View {
    @Environment(\.theme) private var theme
    #if os(iOS)
        @Environment(\.dynamicTypeSize) private var typeSize
    #endif
    let reading: LiveReading
    let part: LivePart
    let look: LiveLook
    var caret = false

    var body: some View {
        #if os(iOS)
            let font = look.font(theme, size: typeSize)
        #else
            let font = look.font(theme)
        #endif
        let baseline = LivePen.baseline(of: font)
        LivePage(reading: reading, part: part, look: look, font: font, caret: caret)
            .allowsHitTesting(false)
            .alignmentGuide(.firstTextBaseline) { _ in baseline }
    }
}

extension LiveLook {
    #if os(macOS)
        @MainActor
        func font(_ theme: AppTheme) -> NSFont {
            LivePen.font(LivePen.Face(look: self, font: theme.appFont, size: theme.textScale)) {
                switch self {
                case .body: KodosiFont.native(theme.appFont, size: theme.scaled(13), weight: .regular)
                case let .heading(level):
                    KodosiFont.native(theme.appFont, size: theme.scaled(level == 1 ? 17 : level == 2 ? 15 : 13), weight: .semibold)
                case .code: .monospacedSystemFont(ofSize: theme.scaled(11), weight: .regular)
                case .thought: KodosiFont.native(theme.appFont, size: theme.scaled(12), weight: .regular)
                }
            }
        }
    #else
        @MainActor
        func font(_ theme: AppTheme, size: DynamicTypeSize) -> UIFont {
            LivePen.font(LivePen.Face(look: self, font: theme.appFont, size: size)) {
                let (style, weight): (UIFont.TextStyle, UIFont.Weight) = switch self {
                case .body: (.body, .regular)
                case let .heading(level): (level == 1 ? .title2 : level == 2 ? .title3 : .headline, .semibold)
                case .code: (.caption1, .regular)
                case .thought: (.footnote, .regular)
                }
                let traits = UITraitCollection(preferredContentSizeCategory: UIContentSizeCategory(size))
                let sized = UIFont.preferredFont(forTextStyle: style, compatibleWith: traits)
                if self == .code {
                    return .monospacedSystemFont(ofSize: sized.pointSize, weight: weight)
                }
                if theme.appFont == .kodosi {
                    let large = UITraitCollection(preferredContentSizeCategory: .large)
                    let points = UIFont.preferredFont(forTextStyle: style, compatibleWith: large).pointSize
                    return UIFontMetrics(forTextStyle: style)
                        .scaledFont(for: KodosiFont.native(.kodosi, size: points, weight: weight), compatibleWith: traits)
                }
                return .systemFont(ofSize: sized.pointSize, weight: weight)
            }
        }

        /// The space that SwiftUI leaves between two lines of a text style when the view sets no line
        /// spacing of its own. TextKit counts it into each line, so the fonts here come without it.
        @MainActor
        func leading(_ theme: AppTheme, size: DynamicTypeSize) -> CGFloat {
            guard case let .heading(level) = self, theme.appFont != .kodosi else { return 0 }
            let traits = UITraitCollection(preferredContentSizeCategory: UIContentSizeCategory(size))
            return UIFont.preferredFont(forTextStyle: level == 1 ? .title2 : level == 2 ? .title3 : .headline, compatibleWith: traits)
                .leading
        }
    #endif

    func tracking(_ theme: AppTheme) -> CGFloat {
        switch self {
        case .body: theme.appFont == .kodosi ? 0 : -0.08 * theme.textScale
        case .heading(1): -0.3
        case .heading(2): -0.2
        case .heading, .code, .thought: 0
        }
    }

    var lineSpacing: CGFloat {
        switch self {
        case .body: 3
        case .heading: 0
        case .code, .thought: 2
        }
    }
}

@MainActor
struct LivePen {
    struct Face: Hashable {
        let look: LiveLook
        let font: AppFont
        #if os(macOS)
            let size: CGFloat
        #else
            let size: DynamicTypeSize
        #endif
    }

    private static var fonts: [Face: KodosiFont.Native] = [:]
    private static var baselines: [KodosiFont.Native: CGFloat] = [:]

    static func font(_ face: Face, make: () -> KodosiFont.Native) -> KodosiFont.Native {
        if let font = fonts[face] {
            return font
        }
        let font = make()
        fonts[face] = font
        return font
    }

    let look: LiveLook
    let lift: CGFloat
    let font: KodosiFont.Native
    private let faces: [KodosiFont.Native]
    private let color: LiveTone
    private let codeGround: LiveTone
    private let link: LiveTone
    private let tracking: CGFloat
    private let paragraph: NSParagraphStyle

    init(_ look: LiveLook, font: KodosiFont.Native, theme: AppTheme, environment: EnvironmentValues) {
        self.look = look
        self.font = font
        #if os(macOS)
            let leading: CGFloat = 0
        #else
            let leading = look.leading(theme, size: environment.dynamicTypeSize)
        #endif
        faces = (0 ..< 8).map { Self.face(font, strong: $0 & 1 != 0, emphasis: $0 & 2 != 0, code: $0 & 4 != 0) }
        func tone(_ color: Color) -> LiveTone {
            #if os(macOS)
                NSColor(cgColor: color.resolve(in: environment).cgColor) ?? .clear
            #else
                UIColor(cgColor: color.resolve(in: environment).cgColor)
            #endif
        }
        color = switch look {
        case .body(quoted: true), .thought: tone(theme.colors.inkMuted)
        case .body, .heading, .code: tone(theme.colors.ink)
        }
        codeGround = tone(theme.colors.ink.opacity(0.08))
        link = tone(theme.colors.accentStrong)
        tracking = look.tracking(theme)
        lift = Self.lift(of: font)
        let paragraph = NSMutableParagraphStyle()
        paragraph.lineSpacing = look.lineSpacing + lift + leading
        self.paragraph = paragraph
    }

    /// What SwiftUI's line is taller than TextKit's on the Mac: SwiftUI rounds the font's ascent and
    /// descent up one by one and TextKit rounds their sum. On iOS neither rounds the line.
    private static func lift(of font: KodosiFont.Native) -> CGFloat {
        #if os(macOS)
            let ascent = font.ascender
            let descent = -font.descender
            let line = ascent + descent + font.leading
            return max(0, ascent.rounded(.up) + descent.rounded(.up) + font.leading.rounded(.up) - line.rounded(.up))
        #else
            return 0
        #endif
    }

    static func baseline(of font: KodosiFont.Native) -> CGFloat {
        if let baseline = baselines[font] {
            return baseline
        }
        let words = NSTextContentStorage()
        let layout = NSTextLayoutManager()
        let room = NSTextContainer(size: .zero)
        room.lineFragmentPadding = 0
        layout.textContainer = room
        words.addTextLayoutManager(layout)
        words.textStorage?.setAttributedString(NSAttributedString(string: "A", attributes: [.font: font]))
        var baseline = font.ascender
        layout.enumerateTextLayoutFragments(from: layout.documentRange.location, options: [.ensuresLayout]) { fragment in
            if let line = fragment.textLineFragments.first {
                baseline = fragment.layoutFragmentFrame.minY + line.typographicBounds.minY + line.glyphOrigin.y
            }
            return false
        }
        baselines[font] = baseline
        return baseline
    }

    func text(_ runs: [ProseRun]) -> NSAttributedString {
        let text = NSMutableAttributedString()
        for run in runs {
            text.append(NSAttributedString(string: run.text, attributes: attributes(
                strong: run.strong, emphasis: run.emphasis, code: run.code, ground: run.code, struck: run.struck,
                linked: run.target != nil,
            )))
        }
        return text
    }

    func code(_ code: String) -> NSAttributedString {
        NSAttributedString(string: code, attributes: attributes())
    }

    func lines(_ blocks: [ProseBlock]) -> NSAttributedString {
        let lines = NSMutableAttributedString()
        for block in blocks {
            let line: NSAttributedString
            switch block.body {
            case let .text(runs), let .heading(_, runs): line = text(runs)
            case let .code(_, code): line = NSAttributedString(string: code, attributes: attributes(code: true))
            case let .table(table):
                line = NSAttributedString(
                    string: ([table.header] + table.rows).map { $0.map(\.plain).joined(separator: ", ") }.joined(separator: "\n"),
                    attributes: attributes(),
                )
            case .rule: continue
            }
            guard line.length > 0 else { continue }
            let sign: String? = switch block.mark {
            case .bullet, .todo: "• "
            case let .number(number): "\(number). "
            case .done: "✓ "
            case nil: nil
            }
            lines.append(NSAttributedString(string: (lines.length > 0 ? "\n" : "") + (sign ?? ""), attributes: attributes()))
            lines.append(line)
        }
        return lines
    }

    private func attributes(
        strong: Bool = false, emphasis: Bool = false, code: Bool = false, ground: Bool = false, struck: Bool = false,
        linked: Bool = false,
    ) -> [NSAttributedString.Key: Any] {
        var attributes: [NSAttributedString.Key: Any] = [
            .font: faces[(strong ? 1 : 0) | (emphasis ? 2 : 0) | (code ? 4 : 0)],
            .foregroundColor: linked ? link : color,
            .paragraphStyle: paragraph,
        ]
        if tracking != 0 {
            attributes[.tracking] = tracking
        }
        if ground {
            attributes[.backgroundColor] = codeGround
        }
        if struck {
            attributes[.strikethroughStyle] = NSUnderlineStyle.single.rawValue
        }
        return attributes
    }

    private static func face(_ font: KodosiFont.Native, strong: Bool, emphasis: Bool, code: Bool) -> KodosiFont.Native {
        guard strong || emphasis || code else { return font }
        var descriptor = font.fontDescriptor
        if code, let mono = descriptor.withDesign(.monospaced) {
            descriptor = mono
        }
        var traits = descriptor.symbolicTraits
        #if os(macOS)
            if strong {
                traits.insert(.bold)
            }
            if emphasis {
                traits.insert(.italic)
            }
            return NSFont(descriptor: descriptor.withSymbolicTraits(traits), size: font.pointSize) ?? font
        #else
            if strong {
                traits.insert(.traitBold)
            }
            if emphasis {
                traits.insert(.traitItalic)
            }
            return UIFont(descriptor: descriptor.withSymbolicTraits(traits) ?? descriptor, size: font.pointSize)
        #endif
    }
}

private struct LivePage {
    let reading: LiveReading
    let part: LivePart
    let look: LiveLook
    let font: KodosiFont.Native
    let caret: Bool

    @MainActor
    func show(in view: LiveTextView, _ environment: EnvironmentValues) {
        let theme = environment.theme
        let key = LiveTextView.Key(
            look: look, font: font, dark: theme.isDark, caret: caret ? (theme.motion.reduced ? .steady : .typing) : nil,
        )
        view.set(reading, part: part, key: key) {
            (
                LivePen(look, font: font, theme: theme, environment: environment),
                Cursor(color: theme.colors.accent, radius: 1, blink: key.caret ?? .steady),
                environment,
            )
        }
    }
}

#if os(macOS)
    extension LivePage: NSViewRepresentable {
        func makeNSView(context _: Context) -> LiveTextView {
            LiveTextView()
        }

        func updateNSView(_ view: LiveTextView, context: Context) {
            show(in: view, context.environment)
        }

        func sizeThatFits(_ proposal: ProposedViewSize, nsView: LiveTextView, context _: Context) -> CGSize? {
            nsView.fit(proposal.width)
        }

        static func dismantleNSView(_ view: LiveTextView, coordinator _: ()) {
            view.leave()
        }
    }
#else
    extension LivePage: UIViewRepresentable {
        func makeUIView(context _: Context) -> LiveTextView {
            LiveTextView()
        }

        func updateUIView(_ view: LiveTextView, context: Context) {
            show(in: view, context.environment)
        }

        func sizeThatFits(_ proposal: ProposedViewSize, uiView: LiveTextView, context _: Context) -> CGSize? {
            uiView.fit(proposal.width)
        }

        static func dismantleUIView(_ view: LiveTextView, coordinator _: ()) {
            view.leave()
        }
    }
#endif

final class LiveTextView: LivePlatformView {
    struct Key: Equatable {
        let look: LiveLook
        let font: KodosiFont.Native
        let dark: Bool
        let caret: CursorBlock.Blink?
    }

    private static let caretSize = CGSize(width: 6, height: 14)

    private let words = NSTextContentStorage()
    private let layout = NSTextLayoutManager()
    private let room = NSTextContainer(size: .zero)
    private var lines: [LiveLine] = []
    private var caret: CALayer?
    private weak var reading: LiveReading?
    private var part = LivePart.lines
    private var key: Key?
    private var pen: LivePen?
    private var caretSpec: (cursor: Cursor, environment: EnvironmentValues)?
    private var used = CGSize.zero

    override init(frame: CGRect) {
        super.init(frame: frame)
        room.lineFragmentPadding = 0
        layout.textContainer = room
        words.addTextLayoutManager(layout)
        #if os(macOS)
            wantsLayer = true
            setAccessibilityElement(true)
            setAccessibilityRole(.staticText)
        #else
            isUserInteractionEnabled = false
            backgroundColor = .clear
            isAccessibilityElement = true
            accessibilityTraits = [.staticText, .updatesFrequently]
            registerForTraitChanges([UITraitDisplayScale.self]) { (view: LiveTextView, _: UITraitCollection) in
                view.rescale()
            }
        #endif
    }

    @available(*, unavailable)
    required init?(coder _: NSCoder) {
        fatalError("init(coder:) is not available")
    }

    #if os(macOS)
        override var isFlipped: Bool {
            true
        }

        override func hitTest(_: NSPoint) -> NSView? {
            nil
        }

        override func accessibilityValue() -> Any? {
            words.textStorage?.string
        }

        override func viewDidChangeBackingProperties() {
            super.viewDidChangeBackingProperties()
            rescale()
        }

        private var scale: CGFloat {
            window?.backingScaleFactor ?? NSScreen.main?.backingScaleFactor ?? 2
        }
    #else
        override var accessibilityLabel: String? {
            get { words.textStorage?.string }
            set {}
        }

        private var scale: CGFloat {
            let value = traitCollection.displayScale
            if value > 0 {
                return value
            }
            return max(window?.screen.scale ?? 2, 1)
        }
    #endif

    private var host: CALayer? {
        layer
    }

    func set(
        _ reading: LiveReading, part: LivePart, key: Key, with make: () -> (LivePen, Cursor, EnvironmentValues),
    ) {
        let moved = self.reading !== reading || self.part != part
        if self.reading !== reading {
            self.reading?.remove(self)
            reading.add(self)
            self.reading = reading
        }
        self.part = part
        guard moved || key != self.key else { return }
        let (pen, cursor, environment) = make()
        self.key = key
        self.pen = pen
        caretSpec = key.caret != nil ? (cursor, environment) : nil
        drawCaret()
        inked(laying: false)
        lay(from: 0, tells: true)
    }

    private func drawCaret() {
        caret?.removeFromSuperlayer()
        caret = nil
        guard let caretSpec else { return }
        let caret = CALayer()
        caret.actions = ["position": NSNull(), "bounds": NSNull()]
        Cursor.draw(caretSpec.cursor, LayerCanvas(layer: caret, size: Self.caretSize, scale: scale, environment: caretSpec.environment))
        host?.addSublayer(caret)
        self.caret = caret
    }

    func leave() {
        reading?.remove(self)
        reading = nil
    }

    func inked() {
        inked(laying: true)
    }

    private func inked(laying: Bool) {
        guard let reading, let pen else { return }
        switch part {
        case let .block(row):
            switch reading.block(at: row)?.body {
            case let .text(runs), let .heading(_, runs): show(pen.text(runs), laying: laying)
            case let .code(_, code): show(pen.code(code), laying: laying)
            case .table, .rule, nil: break
            }
        case .lines:
            show(pen.lines(reading.blocks), laying: laying)
        }
    }

    func fit(_ width: CGFloat?) -> CGSize {
        guard key?.look != .code else { return used }
        guard let width, width.isFinite, width >= 1 else {
            return CGSize(width: width == 0 ? 0 : max(room.size.width, used.width), height: used.height)
        }
        if room.size.width != width {
            room.size = CGSize(width: width, height: 0)
            lay(from: 0, tells: false)
        }
        return CGSize(width: width, height: used.height)
    }

    private func show(_ text: NSAttributedString, laying: Bool) {
        guard let store = words.textStorage else { return }
        let kept = store.sharedStart(with: text)
        guard kept < store.length || kept < text.length else { return }
        words.performEditingTransaction {
            store.replaceCharacters(
                in: NSRange(location: kept, length: store.length - kept),
                with: text.attributedSubstring(from: NSRange(location: kept, length: text.length - kept)),
            )
        }
        if laying {
            lay(from: kept, tells: true)
        }
    }

    private func lay(from changed: Int, tells: Bool) {
        guard let store = words.textStorage, let host else { return }
        let location = store.length > 0 && changed >= store.length ? store.length - 1 : min(changed, store.length)
        let start = (store.string as NSString)
            .paragraphRange(for: NSRange(location: location, length: 0)).location
        var before: [LiveLine] = []
        while let last = lines.last, last.paragraph >= start {
            lines.removeLast()
            if last.paragraph == start {
                before.append(last)
            } else {
                last.removeFromSuperlayer()
            }
        }
        before.reverse()
        var kept = [Bool](repeating: false, count: before.count)
        let scale = scale
        let raised = pen.map { Self.raised($0.font, scale: scale) } ?? 0
        var end: (fragment: NSTextLayoutFragment, line: NSTextLineFragment)?
        let from = words.location(words.documentRange.location, offsetBy: start) ?? words.documentRange.location
        layout.enumerateTextLayoutFragments(from: from, options: [.ensuresLayout]) { fragment in
            let paragraph = self.words.offset(from: self.words.documentRange.location, to: fragment.rangeInElement.location)
            let frame = fragment.layoutFragmentFrame
            for (index, line) in fragment.textLineFragments.enumerated() {
                let drawn = LiveLine.Drawn(fragment, line: line, paragraph: paragraph)
                if paragraph == start, index < before.count, before[index].drawn == drawn,
                   before[index].contentsScale == scale, NSMaxRange(drawn.range) <= changed - start
                {
                    before[index].layoutWidth = frame.width
                    before[index].layoutBottom = frame.maxY
                    self.lines.append(before[index])
                    kept[index] = true
                } else {
                    let layer = LiveLine(line, drawn: drawn, width: frame.width, bottom: frame.maxY, scale: scale, raised: raised)
                    host.insertSublayer(layer, at: UInt32(self.lines.count))
                    self.lines.append(layer)
                }
                end = (fragment, line)
            }
            return true
        }
        for (index, line) in before.enumerated() where !kept[index] {
            line.removeFromSuperlayer()
        }
        let size = CGSize(
            width: (lines.map(\.layoutWidth).max() ?? 0).rounded(.up),
            height: lines.last.map { (($0.layoutBottom + (pen?.lift ?? 0)) * scale - 0.001).rounded(.up) / scale } ?? 0,
        )
        placeCaret(after: end, fallback: lines.last, scale: scale)
        let wraps = key?.look != .code
        guard wraps ? size.height != used.height : size != used else {
            used = size
            return
        }
        used = size
        if tells {
            invalidateIntrinsicContentSize()
        }
    }

    /// SwiftUI on iOS draws a text one pixel higher than TextKit when the font's ascent ends in the
    /// first half of a pixel (seen for 12, 17, 20 and 22 point system fonts on a 3x screen).
    private static func raised(_ font: KodosiFont.Native, scale: CGFloat) -> CGFloat {
        #if os(macOS)
            0
        #else
            (font.ascender * scale).truncatingRemainder(dividingBy: 1) < 0.5 ? 1 / scale : 0
        #endif
    }

    private func placeCaret(
        after end: (fragment: NSTextLayoutFragment, line: NSTextLineFragment)?,
        fallback: LiveLine?,
        scale: CGFloat,
    ) {
        guard let caret, let key else { return }
        var place = CGPoint(x: 0, y: LivePen.baseline(of: key.font) - Self.caretSize.height)
        if let (fragment, line) = end {
            let last = line.locationForCharacter(at: line.characterRange.upperBound)
            let bounds = line.typographicBounds
            place = CGPoint(
                x: fragment.layoutFragmentFrame.minX + bounds.minX + last.x + 3,
                y: fragment.layoutFragmentFrame.minY + bounds.minY + line.glyphOrigin.y - Self.caretSize.height,
            )
        } else if let fallback {
            let last = fallback.line.locationForCharacter(at: fallback.line.characterRange.upperBound)
            place = CGPoint(
                x: fallback.drawn.place.minX + last.x + 3,
                y: fallback.drawn.place.minY + fallback.line.glyphOrigin.y - Self.caretSize.height,
            )
        }
        place = CGPoint(x: (place.x * scale).rounded() / scale, y: (place.y * scale).rounded() / scale)
        caret.frame = CGRect(origin: place, size: Self.caretSize)
    }

    private func rescale() {
        drawCaret()
        lay(from: 0, tells: true)
    }
}

/// One line of the text in a layer of its own, so a new word draws only the line it is on.
private final class LiveLine: CALayer {
    struct Drawn: Equatable {
        let paragraph: Int
        let range: NSRange
        let place: CGRect

        init(_ fragment: NSTextLayoutFragment, line: NSTextLineFragment, paragraph: Int) {
            let frame = fragment.layoutFragmentFrame
            self.paragraph = paragraph
            range = line.characterRange
            place = line.typographicBounds.offsetBy(dx: frame.minX, dy: frame.minY)
        }
    }

    private static let overhang = CGSize(width: 8, height: 4)

    let line: NSTextLineFragment
    let drawn: Drawn
    var layoutWidth: CGFloat
    var layoutBottom: CGFloat
    private let origin: CGPoint

    var paragraph: Int {
        drawn.paragraph
    }

    /// SwiftUI draws each line of a `Text` at the next whole pixel below its place. This layer does
    /// the same, so the line does not move when a `Text` takes its place.
    init(_ line: NSTextLineFragment, drawn: Drawn, width: CGFloat, bottom: CGFloat, scale: CGFloat, raised: CGFloat) {
        self.line = line
        self.drawn = drawn
        layoutWidth = width
        layoutBottom = bottom
        let left = drawn.place.minX.rounded(.down)
        let top = (drawn.place.minY * scale - 0.001).rounded(.up) / scale - raised
        origin = CGPoint(x: drawn.place.minX - left + Self.overhang.width, y: Self.overhang.height)
        super.init()
        contentsScale = scale
        anchorPoint = .zero
        bounds = CGRect(
            x: 0, y: 0, width: (drawn.place.width + 2 * Self.overhang.width).rounded(.up),
            height: (drawn.place.height + 2 * Self.overhang.height).rounded(.up),
        )
        position = CGPoint(x: left - Self.overhang.width, y: top - Self.overhang.height)
        setNeedsDisplay()
    }

    override init(layer: Any) {
        guard let other = layer as? LiveLine else { fatalError("A line layer copies only a line layer") }
        line = other.line
        drawn = other.drawn
        layoutWidth = other.layoutWidth
        layoutBottom = other.layoutBottom
        origin = other.origin
        super.init(layer: layer)
    }

    @available(*, unavailable)
    required init?(coder _: NSCoder) {
        fatalError("init(coder:) is not available")
    }

    override func draw(in context: CGContext) {
        line.draw(at: origin, in: context)
    }

    override func action(forKey _: String) -> (any CAAction)? {
        nil
    }
}

private extension NSAttributedString {
    /// The length of the start that this text and the other one share, with the same looks.
    func sharedStart(with other: NSAttributedString) -> Int {
        let most = min(length, other.length)
        guard most > 0 else { return 0 }
        var same = (string as NSString).commonPrefix(with: other.string, options: .literal).utf16.count
        same = min(same, most)
        var at = 0
        while at < same {
            var mine = NSRange()
            var theirs = NSRange()
            let looks = attributes(at: at, effectiveRange: &mine)
            let otherLooks = other.attributes(at: at, effectiveRange: &theirs)
            guard NSDictionary(dictionary: looks).isEqual(to: otherLooks) else { return at }
            at = min(NSMaxRange(mine), NSMaxRange(theirs))
        }
        guard same < most else { return same }
        return (string as NSString).rangeOfComposedCharacterSequence(at: same).location
    }
}
