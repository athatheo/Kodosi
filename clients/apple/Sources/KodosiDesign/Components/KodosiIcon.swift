import SwiftUI

public struct KodosiIcon: Hashable, Sendable {
    let name: String
    private let solid: String

    init(key: String) {
        name = "kodosi.\(key)"
        solid = "kodosi.\(key).fill"
    }

    init(place: String) {
        name = "kodosi.place.\(place)"
        solid = name
    }

    private init(solid: String) {
        name = solid
        self.solid = solid
    }

    public var fill: KodosiIcon {
        KodosiIcon(solid: solid)
    }
}

public extension Image {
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
