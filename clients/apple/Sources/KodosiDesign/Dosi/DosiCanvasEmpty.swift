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

public struct SessionCanvasEmpty<Actions: View>: View {
    @Environment(\.theme) private var theme
    private let actions: Actions

    public init(@ContentBuilder actions: () -> Actions) {
        self.actions = actions()
    }

    public var body: some View {
        VStack(spacing: 14) {
            Image(icon: .canvas)
                .font(.system(size: 30, weight: .light))
                .foregroundStyle(theme.colors.inkFaint)
            Text("The canvas shows nothing.", bundle: .module)
                .appTextStyle(.callout).foregroundStyle(theme.colors.inkMuted)
            actions
        }
        .padding(24)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}
