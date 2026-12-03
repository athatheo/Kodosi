import KodosiBridge
import KodosiTerminal
import KodosiTerminalSessions
import UIKit

enum TerminalAppearance {
    enum TextSize: String, CaseIterable {
        case smaller
        case standard
        case larger

        static let storageKey = "terminal.textSize"

        var points: Float {
            let usual: Float = ThisDevice.isPad ? 14 : 12
            return switch self {
            case .smaller: usual - 2
            case .standard: usual
            case .larger: usual + 2
            }
        }
    }

    static let fontFamily = "JetBrains Mono"

    static var textSize: TextSize {
        TextSize(rawValue: UserDefaults.standard.string(forKey: TextSize.storageKey) ?? "") ?? .standard
    }

    static func style(look: TerminalLook) -> TerminalStyle {
        TerminalStyle(
            fontFamily: fontFamily,
            fontSize: textSize.points,
            lineHeightAdjustment: 10,
            cursorStyle: .block,
            cursorBlink: false,
            scrollback: TerminalScrollbackBudget(lines: 5000),
            paddingX: 4,
            paddingY: 4,
            minimumContrast: look.minimumContrast,
            palette: look.palette,
        )
    }
}

enum ScreenAwake {
    static let storageKey = "terminal.keepScreenOn"
    private static var sessions = 0
    private static var talks = false

    static func talk(on: Bool) {
        talks = on
        update()
    }

    static func sessionShown() {
        sessions += 1
        update()
    }

    static func sessionGone() {
        sessions = max(0, sessions - 1)
        update()
    }

    static func update() {
        UIApplication.shared.isIdleTimerDisabled = talks || (sessions > 0 && UserDefaults.standard.bool(forKey: storageKey))
    }
}
