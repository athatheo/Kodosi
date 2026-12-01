import KodosiDesign
import SwiftUI

/// The page of More, the last key of a narrow bar: what the bar has no key for, and Settings after it.
struct MoreHome: View {
    @Environment(AppModel.self) private var model
    @Environment(\.theme) private var theme
    @Environment(\.openRoute) private var openRoute

    var body: some View {
        ScrollView {
            VStack(spacing: 22) {
                RestPlaces()
                ListGroup {
                    PlaceRow(title: MainTab.settings.title, count: model.calls(.settings), identifier: "more.settings", open: {
                        openRoute(MainTab.settings)
                    }, mark: {
                        IconTile(symbol: MainTab.settings.symbol, tint: TileTint.graphite, size: 28)
                    })
                }
            }
            .settingsPage()
        }
        .background(theme.colors.surface)
        .tabPage("More")
    }
}

/// The places with no key in a narrow bar, as the rows that open them on the page of the bar's last key.
struct RestPlaces: View {
    @Environment(AppModel.self) private var model
    @Environment(\.openRoute) private var openRoute
    @AppStorage(BarLayout.storageKey) private var layout = BarLayout()

    var body: some View {
        if !layout.rest.isEmpty {
            ListGroup {
                ForEach(layout.rest, id: \.self) { item in
                    PlaceRow(title: item.title, count: item.place.map(model.calls) ?? 0, identifier: "more.\(item.rawValue)", open: {
                        if let place = item.place {
                            openRoute(place)
                        } else {
                            model.notes.raise(.fill)
                        }
                    }, mark: {
                        switch item {
                        case .dosi: DosiFace(mood: .resting, size: 28, still: true)
                        case .projects: IconTile(symbol: item.symbol, tint: TileTint.blue, size: 28)
                        case .machines: IconTile(symbol: item.symbol, tint: TileTint.teal, size: 28)
                        case .notes: IconTile(symbol: item.symbol, tint: TileTint.amber, size: 28)
                        }
                    })
                }
            }
        }
    }
}

private struct PlaceRow<Mark: View>: View {
    let title: String
    let count: Int
    let identifier: String
    let open: () -> Void
    @ContentBuilder let mark: () -> Mark

    var body: some View {
        Button(action: open) {
            ListRow(title: title, leading: mark, trailing: {
                if count > 0 {
                    CountBadge(count: count)
                }
                Disclosure()
            })
        }
        .buttonStyle(ListRowButtonStyle())
        .accessibilityIdentifier(identifier)
    }
}
