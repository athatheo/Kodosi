import SwiftUI

/// On macOS, disabling a scroll view removes its legacy scroll bar and widens the content.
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
