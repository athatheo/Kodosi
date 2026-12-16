#if os(iOS)
    import KodosiBridge
    import UIKit

    class TouchInputView: UIView, UIKeyInput, UIGestureRecognizerDelegate {
        private static let dragDistance: CGFloat = 10
        private static let slowestMomentum: CGFloat = 20

        var target: any InputTarget {
            willSet {
                if target !== newValue {
                    interrupt()
                }
            }
        }

        private var heldInput = InputPresses()
        private let pinch = UIPinchGestureRecognizer()
        private let move = UIPanGestureRecognizer()
        private var keyboard = false
        private var taps = BrowserTaps()
        private var holdStart: CGPoint?
        private var dragging = false
        private var reconcile: Timer?
        var trackpad = false {
            didSet {
                guard oldValue != trackpad else { return }
                interrupt()
            }
        }

        private var pointerButton: ViewerInput.MouseButton?
        private var momentum: CADisplayLink?
        private var momentumVelocity = CGPoint.zero
        private var momentumPoint = CGPoint.zero
        private var touchStoppedMomentum = false

        init(target: any InputTarget) {
            self.target = target
            super.init(frame: .zero)
            backgroundColor = .clear
            let hold = UILongPressGestureRecognizer(target: self, action: #selector(held))
            let tap = UITapGestureRecognizer(target: self, action: #selector(tapped))
            tap.require(toFail: hold)
            let pair = UITapGestureRecognizer(target: self, action: #selector(pairTapped))
            pair.numberOfTouchesRequired = 2
            let scroll = UIPanGestureRecognizer(target: self, action: #selector(scrolled))
            scroll.maximumNumberOfTouches = 1
            pinch.addTarget(self, action: #selector(pinched))
            move.addTarget(self, action: #selector(moved))
            move.minimumNumberOfTouches = 2
            for gesture in [pinch, move] {
                pair.require(toFail: gesture)
                gesture.delegate = self
            }
            for touch in [hold, tap, pair, scroll, pinch, move] {
                touch.allowedTouchTypes = [NSNumber(value: UITouch.TouchType.direct.rawValue)]
                addGestureRecognizer(touch)
            }
            let pointerScroll = UIPanGestureRecognizer(target: self, action: #selector(pointerScrolled))
            pointerScroll.allowedTouchTypes = []
            pointerScroll.allowedScrollTypesMask = .all
            addGestureRecognizer(pointerScroll)
            addGestureRecognizer(UIHoverGestureRecognizer(target: self, action: #selector(hovered)))
        }

        @available(*, unavailable)
        required init?(coder _: NSCoder) {
            nil
        }

        func wantsKeyboard(_ wanted: Bool) {
            guard wanted != keyboard else { return }
            keyboard = wanted
            followKeyboard()
        }

        override func willMove(toWindow newWindow: UIWindow?) {
            if window !== newWindow {
                interrupt()
                let center = NotificationCenter.default
                center.removeObserver(self, name: UIScene.willDeactivateNotification, object: nil)
                center.removeObserver(self, name: UIWindow.didResignKeyNotification, object: nil)
                if let newWindow {
                    if let scene = newWindow.windowScene {
                        center.addObserver(self, selector: #selector(deactivated), name: UIScene.willDeactivateNotification, object: scene)
                    }
                    center.addObserver(self, selector: #selector(deactivated), name: UIWindow.didResignKeyNotification, object: newWindow)
                }
            }
            super.willMove(toWindow: newWindow)
        }

        override func didMoveToWindow() {
            super.didMoveToWindow()
            followKeyboard()
        }

        @discardableResult
        override func resignFirstResponder() -> Bool {
            guard super.resignFirstResponder() else { return false }
            heldInput.releaseKeys(on: target)
            return true
        }

        @objc private func deactivated(_: Notification) {
            interrupt()
        }

        func interrupt() {
            heldInput.release(on: target)
            dragging = false
            holdStart = nil
            pointerButton = nil
            taps.forget()
            clearAim()
            stopMomentum()
        }

        private func followKeyboard() {
            Task { [weak self] in
                await Task.yield()
                guard let self, window != nil else { return }
                if keyboard, !isFirstResponder {
                    becomeFirstResponder()
                } else if !keyboard, isFirstResponder {
                    resignFirstResponder()
                }
            }
        }

        override var canBecomeFirstResponder: Bool {
            true
        }

        var hasText: Bool {
            true
        }

        var autocorrectionType = UITextAutocorrectionType.no
        var autocapitalizationType = UITextAutocapitalizationType.none

        func insertText(_ text: String) {
            if text == "\n", let enter = ViewerKeys.key(hidUsage: 0x28) {
                target.press(enter, typed: nil, down: true, modifiers: [])
                target.press(enter, typed: nil, down: false, modifiers: [])
            } else {
                target.type(text)
            }
        }

        func deleteBackward() {
            guard let backspace = ViewerKeys.key(hidUsage: 0x2A) else { return }
            target.press(backspace, typed: nil, down: true, modifiers: [])
            target.press(backspace, typed: nil, down: false, modifiers: [])
        }

        override func pressesBegan(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
            if !handle(presses, down: true) {
                super.pressesBegan(presses, with: event)
            }
        }

        override func pressesEnded(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
            if !handle(presses, down: false) {
                super.pressesEnded(presses, with: event)
            }
        }

        override func pressesCancelled(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
            if !handle(presses, down: false) {
                super.pressesCancelled(presses, with: event)
            }
        }

        private func handle(_ presses: Set<UIPress>, down: Bool) -> Bool {
            var handled = false
            for press in presses {
                guard let pressed = press.key, let key = ViewerKeys.key(hidUsage: pressed.keyCode.rawValue) else { continue }
                let held = ViewerInput.Modifiers(pressed.modifierFlags)
                let typed = held.isDisjoint(with: [.control, .meta]) ? pressed.characters : pressed.charactersIgnoringModifiers
                heldInput.key(key, typed: typed.isEmpty ? nil : typed, down: down, modifiers: held, on: target)
                handled = true
            }
            return handled
        }

        override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent?) {
            touchStoppedMomentum = momentum != nil
            stopMomentum()
            if !pointer(touches, .mousePressed, event) {
                super.touchesBegan(touches, with: event)
            }
        }

        override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent?) {
            if !pointer(touches, .mouseMoved, event) {
                super.touchesMoved(touches, with: event)
            }
        }

        override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent?) {
            if !pointer(touches, .mouseReleased, event) {
                super.touchesEnded(touches, with: event)
            }
        }

        override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent?) {
            if pointerButton != nil, touches.contains(where: { $0.type == .indirectPointer }) {
                heldInput.releaseButton(on: target, cancelled: true)
                pointerButton = nil
            } else {
                super.touchesCancelled(touches, with: event)
            }
        }

        private func pointer(_ touches: Set<UITouch>, _ type: ViewerInput.MouseEvent, _ event: UIEvent?) -> Bool {
            guard let touch = touches.first(where: { $0.type == .indirectPointer }) else { return false }
            let button: ViewerInput.MouseButton
            if type == .mousePressed {
                guard pointerButton == nil else { return true }
                button = event?.buttonMask.contains(.secondary) == true ? .right : .left
            } else if let pointerButton {
                button = pointerButton
            } else {
                return true
            }
            let accepted = mouse(type, at: touch.location(in: self), button: button, clicks: type == .mouseMoved ? 0 : touch.tapCount,
                                 modifiers: ViewerInput.Modifiers(event?.modifierFlags ?? []))
            if type == .mousePressed, accepted {
                pointerButton = button
            } else if type == .mouseReleased {
                pointerButton = nil
            }
            return true
        }

        private func clearAim() {
            reconcile?.invalidate()
            reconcile = nil
            (target as? ScreenFeed)?.aiming = nil
        }

        private func aim(_ delta: CGPoint = .zero) -> CGPoint? {
            guard trackpad, let screen = target as? ScreenFeed,
                  let location = screen.trackpadPoint(by: delta, in: bounds.size) else { return nil }
            if delta != .zero { reconcileAim() }
            return location
        }

        private func reconcileAim() {
            // A window can report no pointer. The next tap must land where the arrow stopped.
            if (target as? ScreenFeed)?.window == true { return }
            if dragging {
                reconcile?.invalidate()
                reconcile = nil
            } else if let reconcile {
                reconcile.fireDate = Date(timeIntervalSinceNow: 0.18)
            } else {
                let timer = Timer(timeInterval: 0.18, repeats: false) { [weak self] _ in
                    MainActor.assumeIsolated { self?.clearAim() }
                }
                RunLoop.main.add(timer, forMode: .common)
                reconcile = timer
            }
        }

        @objc private func tapped(_ gesture: UITapGestureRecognizer) {
            guard !touchStoppedMomentum else { return }
            let location = aim() ?? gesture.location(in: self)
            click(at: location, button: .left, clicks: taps.click(at: location, time: CACurrentMediaTime()))
        }

        @objc private func pairTapped(_ gesture: UITapGestureRecognizer) {
            taps.forget()
            click(at: aim() ?? gesture.location(in: self), button: .right)
        }

        @objc private func pinched(_ gesture: UIPinchGestureRecognizer) {
            guard gesture.state == .began || gesture.state == .changed else { return }
            target.zoom(by: gesture.scale, at: gesture.location(in: self), in: bounds.size)
            gesture.scale = 1
        }

        @objc private func moved(_ gesture: UIPanGestureRecognizer) {
            guard gesture.state == .began || gesture.state == .changed else { return }
            let moved = gesture.translation(in: self)
            if trackpad, pinch.state == .possible {
                if let location = aim() { scroll(by: moved, at: location) }
            } else {
                target.pan(by: CGSize(width: -moved.x, height: -moved.y), in: bounds.size)
            }
            gesture.setTranslation(.zero, in: self)
        }

        func gestureRecognizer(_ gesture: UIGestureRecognizer, shouldRecognizeSimultaneouslyWith other: UIGestureRecognizer) -> Bool {
            [pinch, move].contains(gesture) && [pinch, move].contains(other)
        }

        @objc private func held(_ gesture: UILongPressGestureRecognizer) {
            let location = gesture.location(in: self)
            switch gesture.state {
            case .began:
                taps.forget()
                holdStart = location
                UISelectionFeedbackGenerator().selectionChanged()
            case .changed:
                guard let start = holdStart else { return }
                if !dragging {
                    guard hypot(location.x - start.x, location.y - start.y) > Self.dragDistance else { return }
                    guard mouse(.mousePressed, at: aim() ?? start, button: .left, clicks: 1) else {
                        holdStart = nil
                        return
                    }
                    dragging = true
                }
                let delta = CGPoint(x: location.x - start.x, y: location.y - start.y)
                mouse(.mouseMoved, at: aim(delta) ?? location, button: .left)
                holdStart = location
            case .ended, .cancelled:
                let dragged = dragging
                dragging = false
                if dragged, gesture.state == .cancelled || trackpad {
                    // A delayed host pointer must not change where the drag ends.
                    heldInput.releaseButton(on: target, cancelled: gesture.state == .cancelled)
                    if gesture.state == .cancelled {
                        clearAim()
                    } else {
                        reconcileAim()
                    }
                } else if dragged {
                    mouse(.mouseReleased, at: location, button: .left, clicks: 1)
                } else if gesture.state == .ended, let start = holdStart {
                    click(at: aim() ?? start, button: .right)
                }
                holdStart = nil
            default:
                break
            }
        }

        @objc private func scrolled(_ gesture: UIPanGestureRecognizer) {
            guard [.began, .changed, .ended].contains(gesture.state) else { return }
            let location = gesture.location(in: self)
            let delta = gesture.translation(in: self)
            gesture.setTranslation(.zero, in: self)
            if trackpad {
                if delta != .zero, let point = aim(delta) {
                    mouse(.mouseMoved, at: point, button: .none)
                }
                return
            }
            scroll(by: delta, at: location)
            if gesture.state == .ended {
                startMomentum(velocity: gesture.velocity(in: self), at: location)
            }
        }

        @objc private func pointerScrolled(_ gesture: UIPanGestureRecognizer) {
            guard gesture.state == .began || gesture.state == .changed else { return }
            stopMomentum()
            scroll(by: gesture.translation(in: self), at: gesture.location(in: self))
            gesture.setTranslation(.zero, in: self)
        }

        @objc private func hovered(_ gesture: UIHoverGestureRecognizer) {
            guard gesture.state == .began || gesture.state == .changed else { return }
            mouse(.mouseMoved, at: gesture.location(in: self), button: .none, modifiers: ViewerInput.Modifiers(gesture.modifierFlags))
        }

        private func scroll(by moved: CGPoint, at location: CGPoint) {
            guard moved != .zero, let placement = target.placement(in: bounds.size),
                  let point = placement.sourcePoint(location, in: bounds.size, clamped: heldInput.button != .none) else { return }
            let fit = placement.fit(in: bounds.size)
            target.send(.mouse(.mouseWheel, x: point.x, y: point.y, deltaX: Double(-moved.x / fit), deltaY: Double(-moved.y / fit)))
        }

        private func startMomentum(velocity: CGPoint, at location: CGPoint) {
            stopMomentum()
            guard window != nil, hypot(velocity.x, velocity.y) > Self.slowestMomentum else { return }
            momentumVelocity = velocity
            momentumPoint = location
            let link = CADisplayLink(target: self, selector: #selector(momentumFrame))
            link.preferredFrameRateRange = CAFrameRateRange(minimum: 30, maximum: 60, preferred: 60)
            link.add(to: .main, forMode: .common)
            momentum = link
        }

        @objc private func momentumFrame(_ link: CADisplayLink) {
            guard link === momentum else {
                link.invalidate()
                return
            }
            let elapsed = CGFloat(max(link.targetTimestamp - link.timestamp, 0))
            let decay = pow(UIScrollView.DecelerationRate.normal.rawValue, elapsed * 1000)
            momentumVelocity = CGPoint(x: momentumVelocity.x * decay, y: momentumVelocity.y * decay)
            guard hypot(momentumVelocity.x, momentumVelocity.y) > Self.slowestMomentum else {
                stopMomentum()
                return
            }
            scroll(by: CGPoint(x: momentumVelocity.x * elapsed, y: momentumVelocity.y * elapsed), at: momentumPoint)
        }

        private func stopMomentum() {
            momentum?.invalidate()
            momentum = nil
        }

        private func click(at location: CGPoint, button: ViewerInput.MouseButton, clicks: Int = 1) {
            guard mouse(.mousePressed, at: location, button: button, clicks: clicks) else { return }
            mouse(.mouseReleased, at: location, button: button, clicks: clicks)
        }

        @discardableResult
        private func mouse(_ type: ViewerInput.MouseEvent, at location: CGPoint, button: ViewerInput.MouseButton,
                           clicks: Int = 0, modifiers: ViewerInput.Modifiers = []) -> Bool
        {
            heldInput.mouse(type, at: location, in: bounds.size, on: target, button: button, clicks: clicks, modifiers: modifiers)
        }
    }
#endif
