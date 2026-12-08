import KodosiBridge
import SwiftUI

struct ChatQuote: View {
    let text: String
    let insert: (String) -> Void
    @Environment(\.dismiss) private var dismiss
    @State private var selected = ""

    init(text: String, insert: @escaping (String) -> Void) {
        self.text = text
        self.insert = insert
    }

    init(text: String, chat: SessionChat) {
        self.init(text: text) {
            chat.quote = $0
            chat.drafted += 1
        }
    }

    var body: some View {
        #if os(macOS)
            VStack(alignment: .leading, spacing: 10) {
                Text("Quote selection", bundle: .module).appTextStyle(.headline)
                QuoteSelection(text: text, selected: $selected)
                HStack {
                    Spacer()
                    Button { dismiss() } label: { Text("Cancel", bundle: .module) }
                        .keyboardShortcut(.cancelAction)
                    Button {
                        quote(selected.isEmpty ? text : selected)
                        dismiss()
                    } label: {
                        Text(selected.isEmpty ? "Quote message" : "Quote selection", bundle: .module)
                    }
                    .keyboardShortcut(.defaultAction)
                }
            }
            .padding(16).frame(minWidth: 350, idealWidth: 460, minHeight: 230, idealHeight: 330)
        #else
            SelectableTextSheet(text: text, quote: quote)
        #endif
    }

    private func quote(_ words: String) {
        guard !words.isEmpty else { return }
        insert(words)
    }
}

#if os(macOS)
    private struct QuoteSelection: NSViewRepresentable {
        let text: String
        @Binding var selected: String

        final class Coordinator: NSObject, NSTextViewDelegate {
            let selected: Binding<String>
            init(_ selected: Binding<String>) {
                self.selected = selected
            }

            func textViewDidChangeSelection(_ notification: Notification) {
                guard let view = notification.object as? NSTextView, let range = Range(view.selectedRange(), in: view.string) else { return }
                selected.wrappedValue = String(view.string[range])
            }
        }

        func makeCoordinator() -> Coordinator {
            Coordinator($selected)
        }

        func makeNSView(context: Context) -> NSScrollView {
            let scroll = NSTextView.scrollableTextView()
            guard let view = scroll.documentView as? NSTextView else { return scroll }
            view.isEditable = false
            view.isSelectable = true
            view.isRichText = false
            view.font = .preferredFont(forTextStyle: .body)
            view.textContainerInset = NSSize(width: 8, height: 8)
            view.string = text
            view.delegate = context.coordinator
            view.setAccessibilityIdentifier("chat.quote.selection")
            return scroll
        }

        func updateNSView(_: NSScrollView, context _: Context) {}
    }
#endif
