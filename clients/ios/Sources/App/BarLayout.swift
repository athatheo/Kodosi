import KodosiDesign
import SwiftUI

enum BarPlace: String, CaseIterable {
    case projects, dosi, machines, notes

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

struct BarLayout: RawRepresentable, Equatable {
    static let storageKey = "bar.layout"

    private(set) var slots: [BarPlace?] = [.notes, .dosi, .projects]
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

    var keyed: [BarPlace] {
        slots.compactMap(\.self)
    }

    var rest: [BarPlace] {
        BarPlace.allCases.filter { !slots.contains($0) }
    }

    mutating func put(_ place: BarPlace?, in slot: Int) {
        if let place, let other = slots.firstIndex(of: place) {
            slots[other] = slots[slot]
        }
        slots[slot] = place
    }
}
