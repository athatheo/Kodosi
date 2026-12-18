#if os(macOS)
    import AppKit
    import KodosiBridge
    import SwiftUI

    extension [ProseBlock] {
        var passages: [ArraySlice<ProseBlock>] {
            var passages: [ArraySlice<ProseBlock>] = []
            var start = startIndex
            while start < endIndex {
                var end = start + 1
                if var bytes = self[start].passageBytes {
                    while end < endIndex, self[end].quote == self[start].quote,
                          let next = self[end].passageBytes, bytes + next <= 16 * 1024
                    {
                        bytes += next
                        end += 1
                    }
                }
                passages.append(self[start ..< end])
                start = end
            }
            return passages
        }
    }

    private extension ProseBlock {
        var passageBytes: Int? {
            textRuns?.reduce(1) { $0 + $1.text.utf8.count }
        }

        func append(_ words: NSAttributedString, to paragraph: NSMutableAttributedString, font: NSFont) -> CGFloat {
            let start = paragraph.length
            paragraph.append(words)
            guard !lists.isEmpty, words.string.contains("\n") else { return 0 }
            let indent = NSAttributedString(string: listIndent(continuing: true), attributes: [.font: font])
            let range = NSRange(location: 0, length: words.length)
            (words.string as NSString).enumerateSubstrings(in: range, options: [.byParagraphs, .reverse, .substringNotRequired]) { _, line, _, _ in
                if line.location > 0, line.length > 0 {
                    paragraph.insert(indent, at: start + line.location)
                }
            }
            return indent.size().width
        }
    }

    struct ProsePassage: View, Equatable {
        let blocks: ArraySlice<ProseBlock>
        let theme: AppTheme

        nonisolated static func == (lhs: Self, rhs: Self) -> Bool {
            lhs.theme.appFont == rhs.theme.appFont && lhs.theme.textScale == rhs.theme.textScale
                && lhs.theme.isDark == rhs.theme.isDark && lhs.blocks == rhs.blocks
        }

        var body: some View {
            let (text, ranges) = attributed()
            Page(text: text, ranges: ranges, measurement: ComposerMeasurement(text))
        }

        private struct Page: View {
            @Environment(\.chatFindQuery) private var query
            let text: NSTextStorage
            let ranges: [NSRange]
            let measurement: ComposerMeasurement

            var body: some View {
                let matches = matches()
                Selectable(text: text, measurement: measurement, matches: matches)
                    .overlay {
                        if let first = matches.first {
                            GeometryReader { proxy in
                                let y = measurement.lineMiddle(at: first.location, width: proxy.size.width)
                                Color.clear.anchorPreference(key: ChatFindLine.self, value: .point(CGPoint(x: 0, y: y))) { $0 }
                            }
                            .allowsHitTesting(false)
                        }
                    }
            }

            private func matches() -> [NSRange] {
                guard let query, !query.isEmpty else { return [] }
                let words = text.string as NSString
                return ranges.compactMap { range in
                    let match = words.range(of: query, options: .caseInsensitive, range: range, locale: .current)
                    return match.location == NSNotFound ? nil : match
                }
            }
        }

        private final class TextView: NSTextView {
            var openLink: OpenURLAction?
            var matches: [NSRange] = []

            override func resignFirstResponder() -> Bool {
                guard super.resignFirstResponder() else { return false }
                if selectedRange().length > 0 { setSelectedRange(NSRange()) }
                return true
            }

            override func clicked(onLink link: Any, at _: Int) {
                if let url = link as? URL { openLink?(url) }
            }

            override func menu(for event: NSEvent) -> NSMenu? {
                let point = convert(event.locationInWindow, from: nil)
                if window?.firstResponder === self, selectedText(at: point) { return super.menu(for: event) }
                var parent = superview
                while let view = parent {
                    if let menu = view.menu(for: event) { return menu }
                    parent = view.superview
                }
                return super.menu(for: event)
            }

            private func selectedText(at point: NSPoint) -> Bool {
                guard let layoutManager, let textContainer else { return false }
                let location = NSPoint(x: point.x - textContainerOrigin.x, y: point.y - textContainerOrigin.y)
                return selectedRanges.contains { value in
                    let range = value.rangeValue
                    guard range.length > 0 else { return false }
                    let glyphs = layoutManager.glyphRange(forCharacterRange: range, actualCharacterRange: nil)
                    var contains = false
                    layoutManager.enumerateEnclosingRects(forGlyphRange: glyphs, withinSelectedGlyphRange: glyphs, in: textContainer) { rect, stop in
                        if rect.contains(location) {
                            contains = true
                            stop.pointee = true
                        }
                    }
                    return contains
                }
            }
        }

        private struct Selectable: NSViewRepresentable {
            let text: NSTextStorage
            let measurement: ComposerMeasurement
            let matches: [NSRange]

            func makeNSView(context _: Context) -> TextView {
                let view = TextView(usingTextLayoutManager: false)
                view.isEditable = false
                view.isSelectable = true
                view.isVerticallyResizable = false
                view.drawsBackground = false
                view.textContainerInset = .zero
                view.textContainer?.lineFragmentPadding = 0
                view.linkTextAttributes = [.cursor: NSCursor.pointingHand]
                return view
            }

            func updateNSView(_ view: TextView, context: Context) {
                view.openLink = context.environment.openURL
                guard let layout = view.layoutManager, view.textStorage !== text || view.matches != matches else { return }
                for range in view.matches {
                    layout.removeTemporaryAttribute(.backgroundColor, forCharacterRange: range)
                }
                if view.textStorage !== text {
                    let selection = view.string.utf16.elementsEqual(text.string.utf16) ? view.selectedRanges : nil
                    // replaceTextStorage would also move the previous page's measurement manager.
                    view.textStorage?.removeLayoutManager(layout)
                    text.addLayoutManager(layout)
                    view.selectedRanges = selection ?? [NSValue(range: NSRange())]
                    view.invalidateIntrinsicContentSize()
                }
                view.matches = matches
                for range in matches {
                    layout.addTemporaryAttribute(.backgroundColor, value: NSColor(context.environment.theme.colors.accentSoft), forCharacterRange: range)
                }
            }

            func sizeThatFits(_ proposal: ProposedViewSize, nsView _: TextView, context _: Context) -> CGSize? {
                guard let width = proposal.width, width.isFinite else { return nil }
                return CGSize(width: width, height: measurement.height(width: width))
            }
        }

        private func attributed() -> (NSTextStorage, [NSRange]) {
            let body = LiveLook.body(quoted: (blocks.first?.quote ?? 0) > 0)
            let font = body.font(theme)
            var pens: [LiveLook: LivePen] = [:]
            let text = NSTextStorage()
            var ranges: [NSRange] = []
            text.beginEditing()
            for index in blocks.indices {
                let block = blocks[index]
                let look: LiveLook
                let runs: [ProseRun]
                switch block.body {
                case let .text(words): (look, runs) = (body, words)
                case let .heading(level, words): (look, runs) = (.heading(level), words)
                default: continue
                }
                let pen = pens[look] ?? LivePen(look, font: look.font(theme), theme: theme, tone: { NSColor($0) })
                pens[look] = pen
                let style = NSMutableParagraphStyle()
                style.lineSpacing = look.lineSpacing + pen.lift
                if case let .heading(level) = look { style.headerLevel = level }
                let inset = block.lists.reduce(CGFloat.zero) { width, digits in
                    width + (ProseSpace.markSample(digits) as NSString).size(withAttributes: [.font: font]).width + ProseSpace.markGap
                }
                style.headIndent = inset
                let paragraph = NSMutableAttributedString(string: block.listIndent(), attributes: [.font: font])
                if let mark = block.mark {
                    let color = mark == .bullet || mark == .todo ? theme.colors.inkFaint : theme.colors.inkMuted
                    let prefix = NSAttributedString(string: mark.label(at: block.lists.count - 1) + " ", attributes: [.font: font, .foregroundColor: NSColor(color)])
                    paragraph.append(prefix)
                }
                let prefixWidth = paragraph.size().width
                let start = paragraph.length
                let continuationWidth = block.append(pen.text(runs, interactive: true), to: paragraph, font: font)
                ranges.append(NSRange(location: text.length + start, length: paragraph.length - start))
                if index + 1 < blocks.endIndex {
                    paragraph.append(NSAttributedString(string: "\n", attributes: [.font: font]))
                }
                let first = (paragraph.string as NSString).paragraphRange(for: NSRange(location: 0, length: 0))
                if first.length < paragraph.length {
                    let rest = NSRange(location: first.length, length: paragraph.length - first.length)
                    style.firstLineHeadIndent = max(0, inset - continuationWidth)
                    paragraph.addAttribute(.paragraphStyle, value: style.copy(), range: rest)
                }
                style.firstLineHeadIndent = max(0, inset - prefixWidth)
                if index > blocks.startIndex { style.paragraphSpacingBefore = ProseSpace.above(block, after: blocks[index - 1]) }
                paragraph.addAttribute(.paragraphStyle, value: style, range: first)
                text.append(paragraph)
            }
            text.endEditing()
            return (text, ranges)
        }
    }

#endif
