import SwiftUI

/// On the Mac a disabled scroll view drops a classic scroll bar, which widens what it shows, so the scroll view itself stays enabled.
public struct SteadyScrollView<Content: View>: View {
    @Environment(\.isEnabled) private var isEnabled
    private let axes: Axis.Set
    private let content: Content

    public init(_ axes: Axis.Set = .vertical, @ContentBuilder content: () -> Content) {
        self.axes = axes
        self.content = content()
    }

    public var body: some View {
        #if os(macOS)
            ScrollView(axes) { content.environment(\.isEnabled, isEnabled) }
                .environment(\.isEnabled, true)
        #else
            ScrollView(axes) { content }
        #endif
    }
}
