import KodosiDesign
import SwiftUI

/// The page of a narrow bar's last key: what the bar has no key for, and Settings after it.
struct MoreHome: View {
    @Environment(\.theme) private var theme
    let rest: [BarCompanion]
    let calls: (MainTab) -> Int
    let open: (MainTab) -> Void
    let notes: () -> Void

    var body: some View {
        ScrollView {
            VStack(spacing: 22) {
                ListGroup {
                    ForEach(rest, id: \.self) { item in
                        if let place = item.place {
                            row(place)
                        } else {
                            row(item.title, identifier: "more.notes", action: notes, mark: {
                                IconTile(symbol: item.symbol, tint: TileTint.amber, size: 28)
                            })
                        }
                    }
                }
                ListGroup {
                    row(.settings)
                }
            }
            .settingsPage()
        }
        .background(theme.colors.surface)
        .tabPage("More")
    }

    private func row(_ place: MainTab) -> some View {
        row(place.title, identifier: "more.\(place)", count: calls(place), action: { open(place) }, mark: {
            switch place {
            case .dosi: DosiFace(mood: .resting, size: 28, still: true)
            case .projects: IconTile(symbol: place.symbol, tint: TileTint.blue, size: 28)
            case .machines: IconTile(symbol: place.symbol, tint: TileTint.teal, size: 28)
            case .terminals, .settings: IconTile(symbol: place.symbol, tint: TileTint.graphite, size: 28)
            }
        })
    }

    private func row(
        _ title: String, identifier: String, count: Int = 0, action: @escaping () -> Void, @ContentBuilder mark: @escaping () -> some View,
    ) -> some View {
        Button(action: action) {
            ListRow(title: title, leading: mark) {
                if count > 0 {
                    CountBadge(count: count)
                }
                Disclosure()
            }
        }
        .buttonStyle(ListRowButtonStyle())
        .accessibilityIdentifier(identifier)
    }
}
