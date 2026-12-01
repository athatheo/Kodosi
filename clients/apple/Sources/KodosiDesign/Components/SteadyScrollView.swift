import SwiftUI

/// A scroll view that keeps its scroll bar while a sheet, My notes or an opened picture disables the
/// window under it. On the Mac a disabled scroll view drops a classic scroll bar, which widens what it
/// shows and moves a centred column or rewraps its lines. So the scroll view itself stays enabled,
/// and what it shows takes the window's state. On an iPhone or iPad it is a plain scroll view.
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
