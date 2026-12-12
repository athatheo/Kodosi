#if os(macOS)
    import AppKit
    import KodosiBridge

    class StreamInputView<Feed: InputTarget>: NSView {
        var feed: Feed {
            willSet {
                if feed !== newValue {
                    interrupt()
                }
            }
        }

        var presses = InputPresses()

        init(feed: Feed) {
            self.feed = feed
            super.init(frame: .zero)
        }

        @available(*, unavailable)
        required init?(coder _: NSCoder) {
            nil
        }

        override var isFlipped: Bool {
            true
        }

        override var acceptsFirstResponder: Bool {
            true
        }

        override func acceptsFirstMouse(for _: NSEvent?) -> Bool {
            true
        }

        override func viewWillMove(toWindow newWindow: NSWindow?) {
            if window !== newWindow {
                interrupt()
                NotificationCenter.default.removeObserver(self, name: NSWindow.didResignKeyNotification, object: nil)
                if let newWindow {
                    NotificationCenter.default.addObserver(self, selector: #selector(windowResignedKey),
                                                           name: NSWindow.didResignKeyNotification, object: newWindow)
                }
            }
            super.viewWillMove(toWindow: newWindow)
        }

        override func resignFirstResponder() -> Bool {
            guard super.resignFirstResponder() else { return false }
            interrupt()
            return true
        }

        @objc private func windowResignedKey(_: Notification) {
            interrupt()
        }

        func interrupt() {
            presses.release(on: feed)
        }

        func track(_: CGPoint) {}

        override func mouseDown(with event: NSEvent) {
            window?.makeFirstResponder(self)
            mouse(.mousePressed, event, button: .left)
        }

        override func mouseUp(with event: NSEvent) {
            mouse(.mouseReleased, event, button: .left)
        }

        override func rightMouseDown(with event: NSEvent) {
            window?.makeFirstResponder(self)
            mouse(.mousePressed, event, button: .right)
        }

        override func rightMouseUp(with event: NSEvent) {
            mouse(.mouseReleased, event, button: .right)
        }

        override func otherMouseDown(with event: NSEvent) {
            mouse(.mousePressed, event, button: .middle)
        }

        override func otherMouseUp(with event: NSEvent) {
            mouse(.mouseReleased, event, button: .middle)
        }

        override func mouseDragged(with event: NSEvent) {
            mouse(.mouseMoved, event, button: .left)
        }

        override func rightMouseDragged(with event: NSEvent) {
            mouse(.mouseMoved, event, button: .right)
        }

        override func otherMouseDragged(with event: NSEvent) {
            mouse(.mouseMoved, event, button: .middle)
        }

        override func mouseMoved(with event: NSEvent) {
            mouse(.mouseMoved, event, button: .none)
        }

        override func scrollWheel(with event: NSEvent) {
            let location = convert(event.locationInWindow, from: nil)
            guard let point = feed.placement(in: bounds.size)?.sourcePoint(location, in: bounds.size, clamped: presses.button != .none) else {
                return
            }
            let scale: CGFloat = event.hasPreciseScrollingDeltas ? 1 : 40
            feed.send(.mouse(.mouseWheel, x: point.x, y: point.y, deltaX: Double(-event.scrollingDeltaX * scale),
                             deltaY: Double(-event.scrollingDeltaY * scale), modifiers: ViewerInput.Modifiers(event.modifierFlags)))
        }

        override func keyDown(with event: NSEvent) {
            if event.modifierFlags.contains(.command) {
                press(event)
            } else {
                key(event, down: true)
            }
        }

        override func keyUp(with event: NSEvent) {
            key(event, down: false)
        }

        func press(_ event: NSEvent) {
            key(event, down: true)
            key(event, down: false)
        }

        private func key(_ event: NSEvent, down: Bool) {
            guard let key = ViewerKeys.key(macKeyCode: event.keyCode) else { return }
            let held = ViewerInput.Modifiers(event.modifierFlags)
            let typed = held.isDisjoint(with: [.control, .meta]) ? event.characters : event.charactersIgnoringModifiers
            presses.key(key, typed: typed?.isEmpty == false ? typed : nil, down: down, modifiers: held, on: feed)
        }

        private func mouse(_ type: ViewerInput.MouseEvent, _ event: NSEvent, button: ViewerInput.MouseButton) {
            let location = convert(event.locationInWindow, from: nil)
            if presses.mouse(type, at: location, in: bounds.size, on: feed, button: button,
                             clicks: type == .mouseMoved ? 0 : event.clickCount, modifiers: ViewerInput.Modifiers(event.modifierFlags))
            {
                track(location)
            }
        }
    }
#endif
