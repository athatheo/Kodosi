import KodosiBridge
import KodosiDesign
import SwiftUI

/// Own the form above the thread. A recycled row must never retarget an open report.
public extension View {
    func showsContentReports() -> some View {
        modifier(ContentReports())
    }
}

private struct ContentReports: ViewModifier {
    private struct Draft: Identifiable {
        let id = UUID()
        let epoch: UInt64
        let target: ReportTarget
        let excerpt: String
    }

    @Environment(AppCore.self) private var app
    @Environment(\.openURL) private var openURL
    @Environment(\.theme) private var theme
    @State private var draft: Draft?

    func body(content: Content) -> some View {
        content
            .environment(\.reportContent, ReportAction { target, text in
                guard app.account.isReady else {
                    if let url = URL(string: "https://kodosi.com/support#report-abuse") { openURL(url) }
                    return
                }
                draft = Draft(epoch: app.accountEpoch, target: target, excerpt: text)
            })
            .onChange(of: app.accountEpoch) { draft = nil }
            .sheet(item: $draft) { item in
                let form = ReportForm(target: item.target, excerpt: item.excerpt) { id, note in
                    guard app.accountEpoch == item.epoch else { throw RuntimeError.accountChanged }
                    try await item.target.submit(id: id, note: note, via: app.commands)
                } cancel: {
                    draft = nil
                } reported: {
                    draft = nil
                    app.confirm(String(localized: "Kodosi got your report."))
                }
                #if os(iOS)
                    ScrollView { form.padding(24).frame(maxWidth: 460).frame(maxWidth: .infinity) }
                        .scrollBounceBehavior(.basedOnSize)
                        .scrollDismissesKeyboard(.interactively)
                        .background(theme.colors.surface)
                        .presentationDetents([.medium, .large])
                        .kodosiSheet()
                #else
                    form.padding(28).frame(width: 420).background(theme.colors.surface)
                #endif
            }
    }
}
