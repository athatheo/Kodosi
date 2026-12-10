import AppKit
import KodosiBridge
import KodosiDesign
import SwiftUI

extension AppDependencies {
    var terminalLook: TerminalLook {
        let appearance = themePreference.resolve(systemColorScheme: systemDark ? .dark : .light)
        return settings.keepsTerminalsDark || appearance.isDark ? .dark : .light
    }

    func watchAppearance() {
        appearanceWatch = NSApp.observe(\.effectiveAppearance, options: [.initial, .new]) { [weak self] _, change in
            let dark = change.newValue?.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua
            MainActor.assumeIsolated { self?.systemChanged(dark: dark) }
        }
        _ = readThemePreference()
        defaultsWatch = NotificationCenter.default.addObserver(
            forName: UserDefaults.didChangeNotification, object: storageBootstrap.defaults, queue: .main,
        ) { [weak self] _ in
            MainActor.assumeIsolated {
                guard let self else { return }
                let themeChanged = self.readThemePreference()
                self.reportLook()
                if themeChanged {
                    self.paintMainWindow()
                }
            }
        }
    }

    func paintMainWindow() {
        let theme = themePreference.resolve(systemColorScheme: systemDark ? .dark : .light)
        AppWindow.main.window?.backgroundColor = NSColor(theme.colors.ground)
    }

    func reportLook() {
        let look = terminalLook
        guard accountKnown, look != reportedLook,
              CommandSink.didAcceptSynchronously(commandSink.send("app.look", ["look": .string(look.rawValue)]))
        else { return }
        reportedLook = look
    }

    private func systemChanged(dark: Bool) {
        guard systemDark != dark else { return }
        systemDark = dark
        reportLook()
        paintMainWindow()
    }

    private func readThemePreference() -> Bool {
        let preference = ThemePreference(rawValue: storageBootstrap.defaults.string(forKey: ThemePreference.storageKey) ?? "") ?? .system
        guard preference != themePreference else { return false }
        themePreference = preference
        return true
    }
}
