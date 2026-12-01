import KodosiDesign
import SwiftUI

struct DocumentSettingsView: View {
    @Environment(\.theme) private var theme
    @AppStorage(DocumentViewers.storageKey) private var viewers = DocumentViewers()

    var body: some View {
        VStack(alignment: .leading, spacing: 22) {
            ListGroup {
                choice("Document viewer", ".docx", symbol: .liveDoc, tint: TileTint.blue, isOn: $viewers.documents)
                    .accessibilityIdentifier("settings.documents.document")
                if viewers.documents {
                    choice("Pages", "When off, the text fits the canvas", symbol: .copy, tint: TileTint.teal,
                           isOn: $viewers.documentPages)
                        .accessibilityIdentifier("settings.documents.document.pages")
                    choice("Dark pages", "When Kodosi is dark", symbol: .moon, tint: TileTint.graphite,
                           isOn: $viewers.darkDocuments)
                        .accessibilityIdentifier("settings.documents.document.dark")
                }
            }
            ListGroup {
                choice("Sheet viewer", ".xlsx", symbol: .sheet, tint: TileTint.green, isOn: $viewers.sheets)
                    .accessibilityIdentifier("settings.documents.sheet")
                if viewers.sheets {
                    choice("Dark sheets", "When Kodosi is dark", symbol: .moon, tint: TileTint.graphite,
                           isOn: $viewers.darkSheets)
                        .accessibilityIdentifier("settings.documents.sheet.dark")
                }
            }
            ListGroup {
                choice("Presentation viewer", ".pptx", symbol: .presentation, tint: TileTint.amber,
                       isOn: $viewers.presentations)
                    .accessibilityIdentifier("settings.documents.presentation")
            }
            ListGroup {
                choice("Text viewer", ".txt, .json, .yaml, .toml, .xml", symbol: .align, tint: TileTint.graphite,
                       isOn: $viewers.texts)
                    .accessibilityIdentifier("settings.documents.text")
            }
            ListGroup(footer: "When a viewer is off, the canvas shows a preview of its files.") {
                choice("PDF viewer", ".pdf", symbol: .docRich, tint: TileTint.red, isOn: $viewers.pdfs)
                    .accessibilityIdentifier("settings.documents.pdf")
                if viewers.pdfs {
                    choice("Dark pages", "When Kodosi is dark", symbol: .moon, tint: TileTint.graphite,
                           isOn: $viewers.darkPdfs)
                        .accessibilityIdentifier("settings.documents.pdf.dark")
                }
            }
        }
        .animation(theme.motion.spring, value: viewers)
    }

    private func choice(_ title: LocalizedStringKey, _ subtitle: LocalizedStringKey, symbol: KodosiIcon, tint: Color,
                        isOn: Binding<Bool>) -> some View
    {
        Toggle(isOn: isOn) {
            HStack(spacing: 12) {
                IconTile(symbol: symbol, tint: tint, size: 28)
                VStack(alignment: .leading, spacing: 2) {
                    Text(title)
                    Text(subtitle).appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
                }
            }
        }
        .padding(.horizontal, 14).frame(minHeight: 52)
        .transition(AnyTransition.rise)
    }
}
