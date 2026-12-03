import KodosiBridge
import KodosiTerminal

public extension TerminalLook {
    var palette: TerminalPalette {
        switch self {
        case .dark: .dark
        case .light: .light
        }
    }

    var minimumContrast: Double {
        switch self {
        case .dark: 1.1
        case .light: 3
        }
    }
}
