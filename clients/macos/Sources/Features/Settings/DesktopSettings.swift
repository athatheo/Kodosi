import Foundation
import KodosiBridge
import Observation

@Observable
final class DesktopSettings {
    private let defaults: UserDefaults
    private static let terminalSettingsKey = "terminal.settings"

    enum TerminalDefaults {
        static let fontFamily = "JetBrains Mono"
        static let fontSize = 14
        static let fontSizeRange = 8 ... 32
        static let lineHeight = 1.1
        static let lineHeightRange = 0.8 ... 2.0
        static let scrollbackLines = 10000
        static let scrollbackRange = 100 ... 100_000
    }

    struct TerminalSettings: Codable, Equatable {
        var fontFamily: String
        var cursorStyle: CursorStyle
        var fontSize: Int
        var lineHeight: Double
        var scrollbackLines: Int
        var cursorBlink: Bool

        static let defaults = TerminalSettings(
            fontFamily: TerminalDefaults.fontFamily,
            cursorStyle: .block,
            fontSize: TerminalDefaults.fontSize,
            lineHeight: TerminalDefaults.lineHeight,
            scrollbackLines: TerminalDefaults.scrollbackLines,
            cursorBlink: false,
        )

        func normalized() -> TerminalSettings {
            var copy = self
            let family = fontFamily.trimmingCharacters(in: .whitespacesAndNewlines)
            copy.fontFamily = family.isEmpty ? TerminalDefaults.fontFamily : family
            copy.fontSize = min(
                max(fontSize, TerminalDefaults.fontSizeRange.lowerBound),
                TerminalDefaults.fontSizeRange.upperBound,
            )
            copy.lineHeight = min(
                max(lineHeight, TerminalDefaults.lineHeightRange.lowerBound),
                TerminalDefaults.lineHeightRange.upperBound,
            )
            copy.scrollbackLines = min(
                max(scrollbackLines, TerminalDefaults.scrollbackRange.lowerBound),
                TerminalDefaults.scrollbackRange.upperBound,
            )
            return copy
        }
    }

    private(set) var terminalSettings = TerminalSettings.defaults
    var lastWorkingDir: String?
    var lastComputer: String?
    var branchFolder: String?
    var keepRunning = true {
        didSet { defaults.set(keepRunning, forKey: Self.keepRunningKey) }
    }

    var keepRunningChosen = false {
        didSet { defaults.set(keepRunningChosen, forKey: Self.keepRunningChosenKey) }
    }

    var opensCanvas = true {
        didSet { defaults.set(opensCanvas, forKey: Self.opensCanvasKey) }
    }

    var keepsTerminalsDark = false {
        didSet { defaults.set(keepsTerminalsDark, forKey: Self.keepsTerminalsDarkKey) }
    }

    var notesKeepOnTop = false {
        didSet { defaults.set(notesKeepOnTop, forKey: Self.notesKeepOnTopKey) }
    }

    var terminalCell: TerminalCell? {
        didSet { defaults.set(try? JSONEncoder().encode(terminalCell), forKey: Self.terminalCellKey) }
    }

    var shortcuts = ShortcutTable() {
        didSet { defaults.set(try? JSONEncoder().encode(shortcuts), forKey: Self.shortcutsKey) }
    }

    var language: String? {
        didSet { AppLanguage.choose(language, in: defaults) }
    }

    var nextLanguage: String {
        language ?? AppLanguage.systemLanguage
    }

    private static let keepRunningKey = "app.keepRunning"
    private static let keepRunningChosenKey = "app.keepRunningChosen"
    private static let opensCanvasKey = "canvas.opensItself"
    private static let keepsTerminalsDarkKey = "terminal.keepsDark"
    private static let notesKeepOnTopKey = "notes.keepOnTop"
    private static let terminalCellKey = "terminal.cell"
    private static let shortcutsKey = "app.shortcuts"

    struct TerminalCell: Codable, Equatable {
        var width: UInt32
        var height: UInt32
        var scale: Double
    }

    enum CursorStyle: String, CaseIterable, Codable {
        case block, bar, underline

        var label: String {
            switch self {
            case .block: String(localized: "Block")
            case .bar: String(localized: "Bar")
            case .underline: String(localized: "Underline")
            }
        }
    }

    init(defaults: UserDefaults = .standard) {
        self.defaults = defaults
        language = AppLanguage.chosen(in: defaults)
        load()
    }

    func commitTerminalSettings(_ candidate: TerminalSettings) -> TerminalSettings {
        terminalSettings = candidate.normalized()
        defaults.set(try? JSONEncoder().encode(terminalSettings), forKey: Self.terminalSettingsKey)
        return terminalSettings
    }

    func save() {
        let d = defaults
        if let dir = lastWorkingDir {
            d.set(dir, forKey: "session.lastWorkingDir")
        } else {
            d.removeObject(forKey: "session.lastWorkingDir")
        }
        if let lastComputer {
            d.set(lastComputer, forKey: "session.lastComputer")
        } else {
            d.removeObject(forKey: "session.lastComputer")
        }
        if let branchFolder {
            d.set(branchFolder, forKey: "session.branchFolder")
        } else {
            d.removeObject(forKey: "session.branchFolder")
        }
    }

    private func load() {
        let d = defaults
        terminalSettings = (d.data(forKey: Self.terminalSettingsKey)
            .flatMap { try? JSONDecoder().decode(TerminalSettings.self, from: $0) } ?? .defaults).normalized()
        lastWorkingDir = d.string(forKey: "session.lastWorkingDir")
        lastComputer = d.string(forKey: "session.lastComputer")
        branchFolder = d.string(forKey: "session.branchFolder")
        keepRunning = d.object(forKey: Self.keepRunningKey) == nil || d.bool(forKey: Self.keepRunningKey)
        keepRunningChosen = d.bool(forKey: Self.keepRunningChosenKey)
        opensCanvas = d.object(forKey: Self.opensCanvasKey) == nil || d.bool(forKey: Self.opensCanvasKey)
        keepsTerminalsDark = d.bool(forKey: Self.keepsTerminalsDarkKey)
        notesKeepOnTop = d.bool(forKey: Self.notesKeepOnTopKey)
        terminalCell = d.data(forKey: Self.terminalCellKey).flatMap { try? JSONDecoder().decode(TerminalCell.self, from: $0) }
        shortcuts = d.data(forKey: Self.shortcutsKey).flatMap { try? JSONDecoder().decode(ShortcutTable.self, from: $0) } ?? ShortcutTable()
    }
}
