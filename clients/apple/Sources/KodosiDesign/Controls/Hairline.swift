import SwiftUI

/// A separator is half a point thick with a minimum of one pixel. Lines between pixels disappeared on
/// non-Retina screens, hiding every other separator.
public struct Hairline: View {
    @Environment(\.theme) private var theme
    @Environment(\.pixelLength) private var pixel
    private let strength: Double

    public init(_ strength: Double = 0.6) {
        self.strength = strength
    }

    public var body: some View {
        Rectangle().fill(theme.colors.hairline.opacity(strength)).frame(height: max(pixel, 0.5))
    }
}
