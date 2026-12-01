import KodosiDesign
import SwiftUI

/// A place that the bar of a narrow screen can show between Terminals and its last key.
enum BarPlace: String, CaseIterable {
    case projects, dosi, machines, notes

    /// The place with pages of its own. My notes have none: they fill a place of the bar, or open over the app.
    var place: MainTab? {
        switch self {
        case .projects: .projects
        case .dosi: .dosi
        case .machines: .machines
        case .notes: nil
        }
    }

    var title: String {
        place?.title ?? String(localized: "My notes")
    }

    var symbol: KodosiIcon {
        place?.symbol ?? .notes
    }

    var barKey: KodosiIcon {
        place?.barKey ?? .placeNotes
    }
}

/// The keys of a narrow screen's bar after Terminals: up to three places in the person's order, then More or
/// Settings. What has no key is on the page of that last key.
struct BarLayout: RawRepresentable, Equatable {
    static let storageKey = "bar.layout"

    /// The three keys between Terminals and the last key. A key with no place takes no room in the bar.
    private(set) var slots: [BarPlace?] = [.notes, .dosi, .projects]
    /// Settings has the last key. Else More has it, and Settings is on the page of More.
    var endsWithSettings = false

    init() {}

    init?(rawValue: String) {
        let names = rawValue.split(separator: ",", omittingEmptySubsequences: false).map(String.init)
        guard names.count == 4, ["more", "settings"].contains(names[3]) else { return nil }
        let slots = names.prefix(3).map(BarPlace.init(rawValue:))
        let places = slots.compactMap(\.self)
        guard Set(places).count == places.count, zip(names, slots).allSatisfy({ $1 != nil || $0.isEmpty }) else { return nil }
        self.slots = slots
        endsWithSettings = names[3] == "settings"
    }

    var rawValue: String {
        (slots.map { $0?.rawValue ?? "" } + [endsWithSettings ? "settings" : "more"]).joined(separator: ",")
    }

    /// The places with a key, in the bar's order.
    var keyed: [BarPlace] {
        slots.compactMap(\.self)
    }

    /// The places with no key, in the order of the page that lists them.
    var rest: [BarPlace] {
        BarPlace.allCases.filter { !slots.contains($0) }
    }

    /// Gives a key to a place, or to none. A place that had another key changes keys with what this key held.
    mutating func put(_ place: BarPlace?, in slot: Int) {
        if let place, let other = slots.firstIndex(of: place) {
            slots[other] = slots[slot]
        }
        slots[slot] = place
    }
}
