import KodosiBridge
import SwiftUI

extension SessionChat {
    var messageDraft: ChatMessageDraft? {
        canWrite && asks.isEmpty ? ChatMessageDraft(chat: self, id: destination) : nil
    }
}

/// A menu or selection can outlive the conversation it came from.
@MainActor
struct ChatMessageDraft: Identifiable {
    fileprivate let chat: SessionChat
    let id: String

    func write(_ words: String) {
        guard chat.messageDraft?.id == id else { return }
        chat.write(words)
    }

    func quote(_ words: String) {
        guard !words.isEmpty, chat.messageDraft?.id == id else { return }
        chat.quote = words
        chat.drafted += 1
    }
}

struct ChatQuote: View {
    let text: String
    let insert: (String) -> Void
    @Environment(\.dismiss) private var dismiss
    #if os(macOS)
        @State private var selected = SelectedWords()
    #endif

    var body: some View {
        #if os(macOS)
            VStack(alignment: .leading, spacing: 10) {
                Text("Quote selection", bundle: .module).appTextStyle(.headline)
                QuoteSelection(text: text, selected: selected)
                HStack {
                    Spacer()
                    Button { dismiss() } label: { Text("Cancel", bundle: .module) }
                        .keyboardShortcut(.cancelAction)
                    Button {
                        quote(selected.isEmpty ? text : selected.words)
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
        let selected: SelectedWords

        final class Coordinator: NSObject, NSTextViewDelegate {
            let selected: SelectedWords
            init(_ selected: SelectedWords) {
                self.selected = selected
            }

            func textViewDidChangeSelection(_ notification: Notification) {
                guard let view = notification.object as? NSTextView else { return }
                selected.update(view.textStorage, range: view.selectedRange())
            }
        }

        func makeCoordinator() -> Coordinator {
            Coordinator(selected)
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
