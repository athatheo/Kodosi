import CoreGraphics
import KodosiBridge

/// A gesture belongs to the view that started it. Only that view can complete it,
/// including when its window resigns or SwiftUI replaces its feed mid-gesture.
@MainActor
struct InputPresses {
    private var drag: (button: ViewerInput.MouseButton, clicks: Int, point: CGPoint)?
    private var keys: [(code: String, release: ViewerInput)] = []

    var button: ViewerInput.MouseButton {
        drag?.button ?? .none
    }

    @discardableResult
    mutating func mouse(_ type: ViewerInput.MouseEvent, at location: CGPoint, in size: CGSize, on target: any InputTarget,
                        button: ViewerInput.MouseButton, clicks: Int = 0, modifiers: ViewerInput.Modifiers = []) -> Bool
    {
        switch type {
        case .mousePressed:
            guard drag == nil, button != .none else { return false }
        case .mouseMoved, .mouseReleased:
            guard button == self.button, type != .mouseReleased || drag != nil else { return false }
        case .mouseWheel:
            return false
        }

        let point = target.placement(in: size)?.sourcePoint(location, in: size, clamped: drag != nil)
        guard let point else {
            if type == .mouseReleased {
                releaseButton(on: target, cancelled: true)
            }
            return false
        }
        if type == .mousePressed {
            drag = (button, clicks, point)
        } else if type == .mouseReleased {
            drag = nil
        } else {
            drag?.point = point
        }
        target.send(.mouse(type, x: point.x, y: point.y, button: button, clicks: clicks, modifiers: modifiers))
        return true
    }

    mutating func key(_ key: ViewerKeys.Key, typed: String?, down: Bool, modifiers: ViewerInput.Modifiers, on target: any InputTarget) {
        if let index = keys.firstIndex(where: { $0.code == key.code }) {
            if !down {
                keys.remove(at: index)
            }
        } else if down {
            keys.append((key.code, .key(key, typed: typed, down: false, modifiers: [])))
        } else {
            return
        }
        target.press(key, typed: typed, down: down, modifiers: modifiers)
    }

    mutating func releaseButton(on target: any InputTarget, cancelled: Bool = false) {
        guard let drag else { return }
        self.drag = nil
        let release = ViewerInput.mouse(.mouseReleased, x: drag.point.x, y: drag.point.y, button: drag.button, clicks: drag.clicks)
        if cancelled {
            target.cancelButton(release)
        } else {
            target.send(release)
        }
    }

    mutating func releaseKeys(on target: any InputTarget) {
        while let key = keys.popLast() {
            target.send(key.release)
        }
    }

    mutating func release(on target: any InputTarget) {
        releaseButton(on: target, cancelled: true)
        releaseKeys(on: target)
    }
}
