import AppKit
import SwiftUI

enum AppWindow: String {
    case main
    case notes

    /// SwiftUI gives the window of a scene the scene's id.
    init?(_ window: NSWindow?) {
        guard let id = window?.identifier?.rawValue else { return nil }
        self.init(rawValue: id)
    }

    var window: NSWindow? {
        NSApp?.windows.first { AppWindow($0) == self }
    }

    func bringToFront() {
        NSApp.activate(ignoringOtherApps: true)
        if let window {
            window.deminiaturize(nil)
            window.makeKeyAndOrderFront(nil)
        }
    }
}

extension EnvironmentValues {
    @Entry var appWindow = AppWindow.main
}

extension NSWindow {
    func titleBarDoubleClicked() {
        switch UserDefaults.standard.string(forKey: "AppleActionOnDoubleClick") {
        case "Minimize": performMiniaturize(nil)
        case "None": break
        default: performZoom(nil)
        }
    }
}
