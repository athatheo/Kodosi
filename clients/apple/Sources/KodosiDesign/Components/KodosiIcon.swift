import SwiftUI

/// An icon of the Kodosi set. The app draws it as a symbol: it takes the size of the font and the foreground style,
/// and sits on the baseline of the words beside it.
public struct KodosiIcon: Hashable, Sendable {
    let name: String
    private let solid: String

    init(key: String) {
        name = "kodosi.\(key)"
        solid = "kodosi.\(key).fill"
    }

    /// The key of a place in the bar of a narrow screen, which has the solid form alone.
    init(place: String) {
        name = "kodosi.place.\(place)"
        solid = name
    }

    private init(solid: String) {
        name = solid
        self.solid = solid
    }

    /// The solid form, for a selected place and for a small mark in a row.
    public var fill: KodosiIcon {
        KodosiIcon(solid: solid)
    }
}

public extension Image {
    /// Accessibility passes over the icon: the control that holds it, or the words beside it, say what it means.
    init(icon: KodosiIcon) {
        self.init(decorative: icon.name, bundle: .module)
    }
}

public extension Label where Title == Text, Icon == Image {
    init(_ title: LocalizedStringKey, icon: KodosiIcon) {
        self.init { Text(title) } icon: { Image(icon: icon) }
    }

    @_disfavoredOverload
    init(_ title: some StringProtocol, icon: KodosiIcon) {
        self.init { Text(title) } icon: { Image(icon: icon) }
    }
}

public extension Button where Label == SwiftUI.Label<Text, Image> {
    init(_ title: LocalizedStringKey, icon: KodosiIcon, role: ButtonRole? = nil, action: @escaping () -> Void) {
        self.init(role: role, action: action) { Label(title, icon: icon) }
    }

    @_disfavoredOverload
    init(_ title: some StringProtocol, icon: KodosiIcon, role: ButtonRole? = nil, action: @escaping () -> Void) {
        self.init(role: role, action: action) { Label(title, icon: icon) }
    }
}
