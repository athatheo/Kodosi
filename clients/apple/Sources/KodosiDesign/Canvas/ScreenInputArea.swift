import KodosiBridge
import SwiftUI

struct ScreenInputArea {
    let feed: ScreenFeed
    let typing: Bool
    let inside: Binding<Bool>
}

extension ScreenFeed {
    func paste(_ text: String?) {
        guard canControl, !window else { return }
        if let text {
            sendClipboard(text)
        }
        guard let key = ViewerKeys.key(macKeyCode: 9) else { return }
        press(key, typed: "v", down: true, modifiers: .meta)
        press(key, typed: "v", down: false, modifiers: .meta)
    }
}

#if os(macOS)
    import AppKit

    extension ScreenInputArea: NSViewRepresentable {
        func makeNSView(context _: Context) -> ScreenInputView {
            ScreenInputView(feed: feed)
        }

        func updateNSView(_ view: ScreenInputView, context _: Context) {
            view.feed = feed
            view.inside = { inside.wrappedValue = $0 }
            view.show(shape: feed.pointer.map(\.shape), of: feed.shapes)
        }

        static func dismantleNSView(_ view: ScreenInputView, coordinator _: ()) {
            view.interrupt()
        }
    }

    final class ScreenInputView: StreamInputView<ScreenFeed> {
        private static let panBand: CGFloat = 36
        private static let fastestPan: CGFloat = 900
        private static let sides: [UInt16: UInt] = [56: 0x02, 60: 0x04, 59: 0x01, 62: 0x2000, 58: 0x20, 61: 0x40, 55: 0x08, 54: 0x10]
        private static let capsLock: UInt16 = 57

        var inside: (Bool) -> Void = { _ in }
        private var shape: UInt64?
        private var cursors: [UInt64: NSCursor] = [:]
        private var pointer: CGPoint?
        private var panning: CADisplayLink?
        private var panned: CFTimeInterval?

        func show(shape: UInt64?, of shapes: [UInt64: ScreenShape]) {
            let visible = shape.flatMap { shapes[$0] == nil ? nil : $0 }
            guard visible != self.shape else { return }
            self.shape = visible
            if let shape = visible, cursors[shape] == nil, let picture = shapes[shape] {
                if cursors.count >= 256 {
                    cursors = cursors.filter { shapes[$0.key] != nil }
                }
                cursors[shape] = NSCursor(image: NSImage(cgImage: picture.image, size: picture.size), hotSpot: picture.hotspot)
            }
            window?.invalidateCursorRects(for: self)
            if pointer != nil, window?.isKeyWindow == true {
                cursor.set()
            }
        }

        private var cursor: NSCursor {
            shape.flatMap { cursors[$0] } ?? .arrow
        }

        override func resetCursorRects() {
            addCursorRect(bounds, cursor: cursor)
        }

        override func updateTrackingAreas() {
            super.updateTrackingAreas()
            for area in trackingAreas {
                removeTrackingArea(area)
            }
            addTrackingArea(NSTrackingArea(rect: .zero, options: [.mouseMoved, .mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect],
                                           owner: self))
        }

        override func interrupt() {
            super.interrupt()
            pointer = nil
            stopPanning()
        }

        override func mouseEntered(with event: NSEvent) {
            track(convert(event.locationInWindow, from: nil))
            inside(true)
        }

        override func mouseExited(with _: NSEvent) {
            pointer = nil
            stopPanning()
            inside(false)
        }

        override func magnify(with event: NSEvent) {
            feed.zoom(by: 1 + event.magnification, at: convert(event.locationInWindow, from: nil), in: bounds.size)
            follow()
        }

        override func smartMagnify(with event: NSEvent) {
            if feed.zoom > 1 {
                feed.showWhole()
            } else {
                feed.zoom(by: 2, at: convert(event.locationInWindow, from: nil), in: bounds.size)
            }
            follow()
        }

        /// AppKit delivers no key up for a key pressed with Command, so `press` sends both at once.
        override func performKeyEquivalent(with event: NSEvent) -> Bool {
            guard window?.firstResponder === self, event.modifierFlags.contains(.command) else { return false }
            if NSApp.mainMenu?.performKeyEquivalent(with: event) == true {
                return true
            }
            press(event)
            return true
        }

        override func flagsChanged(with event: NSEvent) {
            guard let key = ViewerKeys.key(macKeyCode: event.keyCode) else { return }
            let held = ViewerInput.Modifiers(event.modifierFlags)
            if event.keyCode == Self.capsLock {
                feed.send(.key(key, typed: nil, down: true, modifiers: held))
                feed.send(.key(key, typed: nil, down: false, modifiers: held))
            } else if let side = Self.sides[event.keyCode] {
                presses.key(key, typed: nil, down: event.modifierFlags.rawValue & side != 0, modifiers: held, on: feed)
            }
        }

        @objc func paste(_: Any?) {
            guard !feed.window else { return }
            feed.paste(NSPasteboard.general.string(forType: .string))
        }

        private func stopPanning() {
            panning?.invalidate()
            panning = nil
            panned = nil
        }

        override func track(_ location: CGPoint) {
            pointer = location
            follow()
        }

        private func follow() {
            guard feed.control, feed.zoom > 1, pan != .zero else {
                stopPanning()
                return
            }
            if panning == nil {
                let link = displayLink(target: self, selector: #selector(panFrame))
                link.add(to: .main, forMode: .common)
                panning = link
            }
        }

        private var pan: CGSize {
            guard let pointer, bounds.width > Self.panBand * 3, bounds.height > Self.panBand * 3 else { return .zero }
            let speed = { (depth: CGFloat) in Self.fastestPan * min(max(depth / Self.panBand, 0), 1) }
            return CGSize(width: speed(Self.panBand - (bounds.width - pointer.x)) - speed(Self.panBand - pointer.x),
                          height: speed(Self.panBand - (bounds.height - pointer.y)) - speed(Self.panBand - pointer.y))
        }

        @objc private func panFrame(_ link: CADisplayLink) {
            let pan = pan
            guard feed.control, feed.zoom > 1, pan != .zero, let pointer else {
                stopPanning()
                return
            }
            guard let panned else {
                panned = link.timestamp
                return
            }
            self.panned = link.timestamp
            let elapsed = link.timestamp - panned
            let before = feed.placement(in: bounds.size)?.look
            feed.pan(by: CGSize(width: pan.width * elapsed, height: pan.height * elapsed), in: bounds.size)
            guard feed.placement(in: bounds.size)?.look != before else {
                stopPanning()
                return
            }
            presses.mouse(.mouseMoved, at: pointer, in: bounds.size, on: feed, button: presses.button)
        }
    }
#else
    import UIKit

    extension ScreenInputArea: UIViewRepresentable {
        func makeUIView(context _: Context) -> ScreenTouchView {
            ScreenTouchView(target: feed)
        }

        func updateUIView(_ view: ScreenTouchView, context _: Context) {
            view.target = feed
            view.trackpad = feed.trackpad
            view.wantsKeyboard(typing)
        }

        static func dismantleUIView(_ view: ScreenTouchView, coordinator _: ()) {
            view.interrupt()
        }
    }

    final class ScreenTouchView: TouchInputView {
        override func canPerformAction(_ action: Selector, withSender sender: Any?) -> Bool {
            action == #selector(paste(_:)) ? (target as? ScreenFeed)?.window == false && UIPasteboard.general.hasStrings : super.canPerformAction(action, withSender: sender)
        }

        override func paste(_: Any?) {
            guard (target as? ScreenFeed)?.window == false else { return }
            (target as? ScreenFeed)?.paste(UIPasteboard.general.string)
        }
    }
#endif
