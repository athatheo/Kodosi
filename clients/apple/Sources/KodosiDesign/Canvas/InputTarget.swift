import KodosiBridge
import SwiftUI
#if os(macOS)
    import AppKit
#else
    import UIKit
#endif

@MainActor
protocol InputTarget: AnyObject {
    func streamPoint(_ point: CGPoint, in size: CGSize) -> ViewerInput.Point?
    func placement(in size: CGSize) -> VideoPlacement?
    #if os(iOS)
        func zoom(by factor: CGFloat, at anchor: CGPoint, in view: CGSize)
        func pan(by distance: CGSize, in view: CGSize)
    #endif
    func send(_ input: ViewerInput)
}

extension BrowserFeed: InputTarget {
    func streamPoint(_ point: CGPoint, in size: CGSize) -> ViewerInput.Point? {
        browserPoint(point, in: size)
    }
}

extension ScreenFeed: InputTarget {
    func streamPoint(_ point: CGPoint, in size: CGSize) -> ViewerInput.Point? {
        self.point(point, in: size)
    }
}

extension InputTarget {
    func type(_ text: String) {
        for character in text {
            if let key = ViewerKeys.key(character: character) {
                send(.key(.keyDown, key: key.named ?? String(character), code: key.code, text: String(character), keyCode: key.windows))
                send(.key(.keyUp, key: key.named ?? String(character), code: key.code, keyCode: key.windows))
            } else {
                send(.text(String(character)))
            }
        }
    }

    func press(_ key: ViewerKeys.Key, typed: String?, down: Bool, modifiers: ViewerInput.Modifiers) {
        send(.key(key, typed: typed, down: down, modifiers: modifiers))
    }
}

extension ViewerKeys {
    static func key(character: Character) -> Key? {
        guard let ascii = character.asciiValue else { return nil }
        switch character {
        case "a" ... "z", "A" ... "Z":
            let upper = Character(character.uppercased())
            return Key(code: "Key\(upper)", named: nil, windows: Int(upper.asciiValue ?? ascii))
        case "0" ... "9":
            return Key(code: "Digit\(character)", named: nil, windows: Int(ascii))
        case " ":
            return Key(code: "Space", named: " ", windows: 32)
        default:
            return nil
        }
    }
}

#if os(macOS)
    extension ViewerInput.Modifiers {
        init(_ flags: NSEvent.ModifierFlags) {
            self = []
            if flags.contains(.option) {
                insert(.alt)
            }
            if flags.contains(.control) {
                insert(.control)
            }
            if flags.contains(.command) {
                insert(.meta)
            }
            if flags.contains(.shift) {
                insert(.shift)
            }
        }
    }
#else
    extension ViewerInput.Modifiers {
        init(_ flags: UIKeyModifierFlags) {
            self = []
            if flags.contains(.alternate) {
                insert(.alt)
            }
            if flags.contains(.control) {
                insert(.control)
            }
            if flags.contains(.command) {
                insert(.meta)
            }
            if flags.contains(.shift) {
                insert(.shift)
            }
        }
    }
#endif
