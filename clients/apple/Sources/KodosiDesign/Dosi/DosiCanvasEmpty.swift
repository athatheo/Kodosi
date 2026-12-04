import KodosiBridge
import SwiftUI

public struct DosiCanvasEmpty: View {
    @Environment(\.theme) private var theme
    private let canvas: RuntimeSession

    public init(canvas: RuntimeSession) {
        self.canvas = canvas
    }

    public var body: some View {
        VStack(spacing: 10) {
            DosiFace(mood: canvas.isConnected ? .resting : .off, size: 44, still: true)
            Group {
                if canvas.isConnected {
                    Text("The canvas shows nothing.", bundle: .module)
                } else {
                    Text(verbatim: canvas.statusLabel)
                }
            }
            .appTextStyle(.callout).foregroundStyle(theme.colors.inkMuted)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}
