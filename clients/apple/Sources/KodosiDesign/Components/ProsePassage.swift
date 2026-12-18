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
    }

    struct ProsePassage: NSViewRepresentable, Equatable {
        let blocks: ArraySlice<ProseBlock>

        final class TextView: NSTextView {
            var openLink: OpenURLAction?
            lazy var measurement = ComposerMeasurement(self)

            override func clicked(onLink link: Any, at _: Int) {
                if let url = link as? URL { openLink?(url) }
            }

            override func menu(for event: NSEvent) -> NSMenu? {
                let point = convert(event.locationInWindow, from: nil)
                if selectedText(at: point) { return super.menu(for: event) }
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

        func makeNSView(context _: Context) -> TextView {
            let view = TextView(usingTextLayoutManager: false)
            view.isEditable = false
            view.isSelectable = true
            view.isVerticallyResizable = false
            view.drawsBackground = false
            view.textContainerInset = .zero
            view.textContainer?.lineFragmentPadding = 0
            view.linkTextAttributes = [:]
            return view
        }

        func updateNSView(_ view: TextView, context: Context) {
            view.openLink = context.environment.openURL
            let text = attributed(in: context.environment)
            guard let storage = view.textStorage, !storage.isEqual(to: text) else { return }
            let selection = view.selectedRanges
            let keep = storage.string == text.string
            storage.setAttributedString(text)
            if keep { view.selectedRanges = selection }
        }

        func sizeThatFits(_ proposal: ProposedViewSize, nsView view: TextView, context _: Context) -> CGSize? {
            guard let width = proposal.width, width.isFinite else { return nil }
            return CGSize(width: width, height: view.measurement.height(width: width))
        }

        private func attributed(in environment: EnvironmentValues) -> NSAttributedString {
            let theme = environment.theme
            let body = LiveLook.body(quoted: (blocks.first?.quote ?? 0) > 0)
            let font = body.font(theme)
            var pens: [LiveLook: LivePen] = [:]
            let text = NSMutableAttributedString()
            for index in blocks.indices {
                let block = blocks[index]
                let look: LiveLook
                let runs: [ProseRun]
                switch block.body {
                case let .text(words): (look, runs) = (body, words)
                case let .heading(level, words): (look, runs) = (.heading(level), words)
                default: continue
                }
                let pen = pens[look] ?? LivePen(look, font: look.font(theme), theme: theme, environment: environment)
                pens[look] = pen
                let style = NSMutableParagraphStyle()
                style.lineSpacing = look.lineSpacing + pen.lift
                if case let .heading(level) = look { style.headerLevel = level }
                let inset = block.lists.reduce(CGFloat.zero) { width, digits in
                    width + (ProseSpace.markSample(digits) as NSString).size(withAttributes: [.font: font]).width + ProseSpace.markGap
                }
                style.headIndent = inset
                style.firstLineHeadIndent = inset
                let paragraph = NSMutableAttributedString()
                var prefixWidth: CGFloat = 0
                if let mark = block.mark {
                    let color = mark == .bullet || mark == .todo ? theme.colors.inkFaint : theme.colors.inkMuted
                    let prefix = NSAttributedString(string: mark.label(at: block.lists.count - 1) + " ", attributes: [.font: font, .foregroundColor: NSColor(color)])
                    prefixWidth = prefix.size().width
                    paragraph.append(prefix)
                }
                paragraph.append(pen.text(runs))
                if index + 1 < blocks.endIndex {
                    paragraph.append(NSAttributedString(string: "\n", attributes: [.font: font]))
                }
                let first = (paragraph.string as NSString).paragraphRange(for: NSRange(location: 0, length: 0))
                if first.length < paragraph.length {
                    let rest = NSRange(location: first.length, length: paragraph.length - first.length)
                    paragraph.addAttribute(.paragraphStyle, value: style.copy(), range: rest)
                }
                style.firstLineHeadIndent = max(0, inset - prefixWidth)
                if index > blocks.startIndex { style.paragraphSpacingBefore = ProseSpace.above(block, after: blocks[index - 1]) }
                paragraph.addAttribute(.paragraphStyle, value: style, range: first)
                text.append(paragraph)
            }
            return text
        }
    }

#endif
