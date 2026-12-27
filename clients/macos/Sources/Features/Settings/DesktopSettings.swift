import Foundation
import KodosiBridge
import KodosiTerminal
import Observation

@Observable
final class DesktopSettings {
    struct TerminalSettings: Codable, Equatable {
        static let fontSizes = 8 ... 32
        static let lineHeights = 0.8 ... 2.0
        static let scrollbacks = 100 ... 100_000
        static let ownFont = "JetBrains Mono"

        var fontFamily = ownFont
        var cursorStyle = TerminalCursorStyle.block
        var fontSize = 14
        var lineHeight = 1.1
        var scrollbackLines = 10000
        var cursorBlink = false

        func normalized() -> TerminalSettings {
            var copy = self
            let family = fontFamily.trimmingCharacters(in: .whitespacesAndNewlines)
            copy.fontFamily = family.isEmpty ? Self.ownFont : family
            copy.fontSize = fontSize.clamped(to: Self.fontSizes)
            copy.lineHeight = lineHeight.clamped(to: Self.lineHeights)
            copy.scrollbackLines = scrollbackLines.clamped(to: Self.scrollbacks)
            return copy
        }
    }

    struct TerminalCell: Codable, Equatable {
        var width: UInt32
        var height: UInt32
        var scale: Double
    }

    private enum Key {
        static let terminal = "terminal.settings"
        static let terminalCell = "terminal.cell"
        static let keepsTerminalsDark = "terminal.keepsDark"
        static let lastWorkingDir = "session.lastWorkingDir"
        static let branchFolder = "session.branchFolder"
        static let keepRunning = "app.keepRunning"
        static let keepRunningChosen = "app.keepRunningChosen"
        static let shortcuts = "app.shortcuts"
        static let opensCanvas = "canvas.opensItself"
        static let showsCode = "canvas.showsCode"
        static let codeServers = "canvas.codeServers"
        static let notesKeepOnTop = "notes.keepOnTop"
    }

    private let defaults: UserDefaults
    private(set) var terminalSettings: TerminalSettings {
        didSet { keep(terminalSettings, Key.terminal) }
    }

    var terminalCell: TerminalCell? {
        didSet { keep(terminalCell, Key.terminalCell) }
    }

    var keepsTerminalsDark: Bool {
        didSet { defaults.set(keepsTerminalsDark, forKey: Key.keepsTerminalsDark) }
    }

    var lastWorkingDir: String? {
        didSet { defaults.set(lastWorkingDir, forKey: Key.lastWorkingDir) }
    }

    var branchFolder: String? {
        didSet { defaults.set(branchFolder, forKey: Key.branchFolder) }
    }

    var keepRunning: Bool {
        didSet { defaults.set(keepRunning, forKey: Key.keepRunning) }
    }

    var keepRunningChosen: Bool {
        didSet { defaults.set(keepRunningChosen, forKey: Key.keepRunningChosen) }
    }

    var opensCanvas: Bool {
        didSet { defaults.set(opensCanvas, forKey: Key.opensCanvas) }
    }

    var showsCode: Bool {
        didSet { defaults.set(showsCode, forKey: Key.showsCode) }
    }

    /// Whether a jump in Code asks the language's server. Someone can read without one.
    var codeServers: Bool {
        didSet { defaults.set(codeServers, forKey: Key.codeServers) }
    }

    var notesKeepOnTop: Bool {
        didSet { defaults.set(notesKeepOnTop, forKey: Key.notesKeepOnTop) }
    }

    var shortcuts: ShortcutTable {
        didSet { keep(shortcuts, Key.shortcuts) }
    }

    var language: String? {
        didSet { AppLanguage.choose(language, in: defaults) }
    }

    var nextLanguage: String {
        language ?? AppLanguage.systemLanguage
    }

    init(defaults: UserDefaults = .standard) {
        func kept<Value: Decodable>(_ key: String) -> Value? {
            defaults.data(forKey: key).flatMap { try? JSONDecoder().decode(Value.self, from: $0) }
        }
        self.defaults = defaults
        terminalSettings = (kept(Key.terminal) ?? TerminalSettings()).normalized()
        terminalCell = kept(Key.terminalCell)
        keepsTerminalsDark = defaults.bool(forKey: Key.keepsTerminalsDark)
        lastWorkingDir = defaults.string(forKey: Key.lastWorkingDir)
        branchFolder = defaults.string(forKey: Key.branchFolder)
        keepRunning = defaults.object(forKey: Key.keepRunning) == nil || defaults.bool(forKey: Key.keepRunning)
        keepRunningChosen = defaults.bool(forKey: Key.keepRunningChosen)
        opensCanvas = defaults.object(forKey: Key.opensCanvas) == nil || defaults.bool(forKey: Key.opensCanvas)
        showsCode = defaults.bool(forKey: Key.showsCode)
        codeServers = defaults.object(forKey: Key.codeServers) == nil || defaults.bool(forKey: Key.codeServers)
        notesKeepOnTop = defaults.bool(forKey: Key.notesKeepOnTop)
        shortcuts = kept(Key.shortcuts) ?? ShortcutTable()
        language = AppLanguage.chosen(in: defaults)
    }

    func commitTerminalSettings(_ candidate: TerminalSettings) -> TerminalSettings {
        terminalSettings = candidate.normalized()
        return terminalSettings
    }

    private func keep(_ value: some Encodable?, _ key: String) {
        defaults.set(value.flatMap { try? JSONEncoder().encode($0) }, forKey: key)
    }
}
