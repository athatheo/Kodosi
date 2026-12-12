import KodosiBridge
import SwiftUI
#if os(macOS)
    import AppKit
#else
    import UIKit
#endif

/// Track native UTF-16 offsets while dragging. Only materialize the selected words when quoting.
@MainActor
@Observable
final class SelectedWords {
    private(set) var isEmpty = true
    @ObservationIgnored private weak var storage: NSTextStorage?
    @ObservationIgnored private var range = NSRange()

    func update(_ storage: NSTextStorage?, range: NSRange) {
        self.storage = storage
        self.range = range
        let empty = storage == nil || range.length == 0 || range.location == NSNotFound
        if empty != isEmpty {
            isEmpty = empty
        }
    }

    var words: String {
        guard !isEmpty, let storage, range.location >= 0, range.location <= storage.length,
              range.length > 0, range.length <= storage.length - range.location else { return "" }
        return (storage.string as NSString).substring(with: range)
    }
}

#if os(iOS)
    public struct SelectableTextSheet: View {
        @Environment(\.theme) private var theme
        @Environment(\.dismiss) private var dismiss
        let text: String
        let quote: ((String) -> Void)?
        @State private var selection = SelectedWords()

        public init(text: String, quote: ((String) -> Void)? = nil) {
            self.text = text
            self.quote = quote
        }

        public var body: some View {
            NavigationStack {
                SelectableText(
                    text: text, color: UIColor(theme.colors.ink), code: UIColor(theme.colors.ink.opacity(0.08)),
                    tint: UIColor(theme.colors.accent), selection: selection,
                )
                .padding(.horizontal, 16)
                .background(theme.colors.surface)
                .navigationTitle(Text("Select text", bundle: .module))
                .navigationBarTitleDisplayMode(.inline)
                .toolbar {
                    ToolbarItem(placement: .cancellationAction) {
                        IconButton(title: "Done", bundle: .module, symbol: .close, identifier: "text.select.done", size: 32) {
                            dismiss()
                        }
                    }
                    .sharedBackgroundVisibility(.hidden)
                    if let quote {
                        ToolbarItem(placement: .confirmationAction) {
                            Button { quote(selection.words); dismiss() } label: { Text("Quote selection", bundle: .module) }
                                .disabled(selection.isEmpty)
                        }
                    }
                }
            }
            .presentationDetents([.medium, .large])
            .kodosiSheet()
        }
    }

    private struct SelectableText: UIViewRepresentable {
        let text: String
        let color: UIColor
        let code: UIColor
        let tint: UIColor
        let selection: SelectedWords
        @Environment(\.dynamicTypeSize) private var typeSize
        @Environment(\.legibilityWeight) private var weight

        struct Content: Equatable {
            let text: String
            let color: UIColor
            let code: UIColor
            let size: DynamicTypeSize
            let weight: LegibilityWeight?
        }

        final class Shown: NSObject, UITextViewDelegate {
            var content: Content?
            let selection: SelectedWords

            init(_ selection: SelectedWords) {
                self.selection = selection
            }

            func textViewDidChangeSelection(_ textView: UITextView) {
                selection.update(textView.textStorage, range: textView.selectedRange)
            }
        }

        func makeCoordinator() -> Shown {
            Shown(selection)
        }

        func makeUIView(context: Context) -> UITextView {
            let view = UITextView()
            view.isEditable = false
            view.isSelectable = true
            view.delegate = context.coordinator
            view.backgroundColor = .clear
            view.adjustsFontForContentSizeCategory = true
            view.dataDetectorTypes = [.link]
            view.textContainerInset = UIEdgeInsets(top: 16, left: 0, bottom: 24, right: 0)
            view.accessibilityIdentifier = "text.select.text"
            return view
        }

        func updateUIView(_ view: UITextView, context: Context) {
            view.tintColor = tint
            let content = Content(text: text, color: color, code: code, size: typeSize, weight: weight)
            let previous = context.coordinator.content
            guard previous != content else { return }
            context.coordinator.content = content
            let range = view.selectedRange
            view.attributedText = SelectableProse(color: color, code: code).text(text)
            if previous?.text == text, range.location != NSNotFound, NSMaxRange(range) <= view.textStorage.length {
                view.selectedRange = range
            }
        }
    }

    private struct SelectableProse {
        let color: UIColor
        let code: UIColor
        private var body: UIFont {
            .preferredFont(forTextStyle: .body)
        }

        func text(_ text: String) -> NSAttributedString {
            let shown = NSMutableAttributedString()
            for block in ProseBlock.blocks(of: text) {
                if shown.length > 0 {
                    shown.append(NSAttributedString(string: block.lists.isEmpty ? "\n\n" : "\n", attributes: [.font: body]))
                }
                let sign: String? = switch block.mark {
                case .bullet: "•"
                case let .number(number): "\(number)."
                case .done: "☑"
                case .todo: "☐"
                case nil: nil
                }
                let inset = String(repeating: "    ", count: max(block.lists.count - (sign == nil ? 0 : 1), 0))
                shown.append(NSAttributedString(string: inset + (sign.map { $0 + " " } ?? ""), attributes: [.font: body]))
                switch block.body {
                case let .text(runs):
                    shown.append(inline(runs, font: body))
                case let .heading(_, runs):
                    shown.append(inline(runs, font: .preferredFont(forTextStyle: .headline)))
                case let .code(_, lines):
                    shown.append(NSAttributedString(string: lines, attributes: [.font: mono(.footnote)]))
                case let .table(table):
                    shown.append(self.table(table))
                case .rule:
                    break
                }
            }
            shown.addAttribute(.foregroundColor, value: color, range: NSRange(location: 0, length: shown.length))
            return shown
        }

        private func inline(_ runs: [ProseRun], font: UIFont) -> NSAttributedString {
            let shown = NSMutableAttributedString()
            for run in runs {
                var intent: InlinePresentationIntent = []
                if run.strong {
                    intent.insert(.stronglyEmphasized)
                }
                if run.emphasis {
                    intent.insert(.emphasized)
                }
                var attributes: [NSAttributedString.Key: Any] = [:]
                if run.code {
                    intent.insert(.code)
                    attributes[.backgroundColor] = code
                }
                if run.struck {
                    attributes[.strikethroughStyle] = NSUnderlineStyle.single.rawValue
                }
                if let target = run.target {
                    attributes[.link] = target
                }
                attributes[.font] = styled(font, intent)
                shown.append(NSAttributedString(string: run.text, attributes: attributes))
            }
            return shown
        }

        private func styled(_ font: UIFont, _ intent: InlinePresentationIntent) -> UIFont {
            if intent.contains(.code) {
                return UIFontMetrics(forTextStyle: .body)
                    .scaledFont(for: .monospacedSystemFont(ofSize: font.pointSize * 0.94, weight: .regular))
            }
            var traits = font.fontDescriptor.symbolicTraits
            if intent.contains(.stronglyEmphasized) {
                traits.insert(.traitBold)
            }
            if intent.contains(.emphasized) {
                traits.insert(.traitItalic)
            }
            guard let descriptor = font.fontDescriptor.withSymbolicTraits(traits) else { return font }
            return UIFont(descriptor: descriptor, size: 0)
        }

        private func mono(_ style: UIFont.TextStyle) -> UIFont {
            let size = UIFont.preferredFont(forTextStyle: style).pointSize
            return UIFontMetrics(forTextStyle: style).scaledFont(for: .monospacedSystemFont(ofSize: size, weight: .regular))
        }

        private func table(_ table: ProseTable) -> NSAttributedString {
            let header = styled(body, .stronglyEmphasized)
            let rows = (table.header.isEmpty ? [] : [(table.header, header)]) + table.rows.map { ($0, body) }
            let columns = table.sides.count
            let cells = rows.map { row, font in row.map { inline($0, font: font) } }
            var stops: [NSTextTab] = []
            var end: CGFloat = 0
            for column in 0 ..< max(columns - 1, 0) {
                end += (cells.map { ceil($0[column].size().width) }.max() ?? 0) + 18
                stops.append(NSTextTab(textAlignment: .natural, location: end))
            }
            let paragraph = NSMutableParagraphStyle()
            paragraph.tabStops = stops
            paragraph.paragraphSpacing = 7
            let shown = NSMutableAttributedString()
            for (index, row) in cells.enumerated() {
                if index > 0 {
                    shown.append(NSAttributedString(string: "\n", attributes: [.font: body]))
                }
                for (column, cell) in row.enumerated() {
                    if column > 0 {
                        shown.append(NSAttributedString(string: "\t", attributes: [.font: body]))
                    }
                    shown.append(cell)
                }
            }
            shown.addAttribute(.paragraphStyle, value: paragraph, range: NSRange(location: 0, length: shown.length))
            return shown
        }
    }
#endif
