#if os(macOS)
import AppKit

extension AppTerminalView {
    func setupTrackingArea() {
        let options: NSTrackingArea.Options = [
            .mouseEnteredAndExited,
            .mouseMoved,
            .inVisibleRect,
            .activeAlways,
        ]
        let area = NSTrackingArea(
            rect: bounds,
            options: options,
            owner: self,
            userInfo: nil
        )
        addTrackingArea(area)
    }

    override open func updateTrackingAreas() {
        super.updateTrackingAreas()
        trackingAreas.forEach { removeTrackingArea($0) }
        setupTrackingArea()
    }

    override open var acceptsFirstResponder: Bool {
        true
    }

    override open func becomeFirstResponder() -> Bool {
        let result = super.becomeFirstResponder()
        if result {
            let focused = window?.isKeyWindow == true
            core.setFocus(focused)
            onFocusChange?(focused)
        }
        return result
    }

    override open func resignFirstResponder() -> Bool {
        let result = super.resignFirstResponder()
        if result {
            core.setFocus(false)
            onFocusChange?(false)
        }
        return result
    }

    override open func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        removeWindowObservers()
        core.setWindowVisible(startsVisible)
        if window != nil {
            if surface == nil {
                core.rebuildIfReady()
            } else {
                core.synchronizeDisplayID()
                core.synchronizeMetrics()
            }
            updateLayerScale()
            updateColorScheme()
            drawIfCovered()

            NotificationCenter.default.addObserver(
                self,
                selector: #selector(windowDidBecomeKey),
                name: NSWindow.didBecomeKeyNotification,
                object: window
            )
            NotificationCenter.default.addObserver(
                self,
                selector: #selector(windowDidResignKey),
                name: NSWindow.didResignKeyNotification,
                object: window
            )
            NotificationCenter.default.addObserver(
                self,
                selector: #selector(windowDidChangeScreen),
                name: NSWindow.didChangeScreenNotification,
                object: window
            )
            NotificationCenter.default.addObserver(
                self,
                selector: #selector(windowVisibilityDidChange),
                name: NSWindow.didChangeOcclusionStateNotification,
                object: window
            )
            for name in [NSApplication.didHideNotification, NSApplication.didUnhideNotification] {
                NotificationCenter.default.addObserver(
                    self,
                    selector: #selector(windowVisibilityDidChange),
                    name: name,
                    object: NSApplication.shared
                )
            }
        } else {
            core.setFocus(false)
            onFocusChange?(false)
        }
    }

    /// A window that was never on screen reports no occlusion yet. Its terminals draw, so that
    /// the window appears with their first frame.
    private var startsVisible: Bool {
        guard let window, !NSApplication.shared.isHidden, !window.isMiniaturized else { return false }
        return window.occlusionState.contains(.visible) || !window.isVisible
    }

    @objc func windowVisibilityDidChange(_: Notification) {
        core.setWindowVisible(window?.occlusionState.contains(.visible) == true)
    }

    @objc func windowDidBecomeKey(_: Notification) {
        let focused = window?.isKeyWindow == true
            && window?.firstResponder === self
        core.setFocus(focused)
        onFocusChange?(focused)
    }

    @objc func windowDidResignKey(_: Notification) {
        core.setFocus(false)
        onFocusChange?(false)
    }

    @objc func windowDidChangeScreen(_ notification: Notification) {
        guard let changedWindow = notification.object as? NSWindow,
              changedWindow === window
        else { return }
        core.synchronizeDisplayID()
        DispatchQueue.main.async { [weak self, weak changedWindow] in
            guard let self,
                  let changedWindow,
                  changedWindow === window
            else { return }
            updateLayerScale()
            core.synchronizeMetrics()
        }
    }

    private func removeWindowObservers() {
        NotificationCenter.default.removeObserver(
            self,
            name: NSWindow.didBecomeKeyNotification,
            object: nil
        )
        NotificationCenter.default.removeObserver(
            self,
            name: NSWindow.didResignKeyNotification,
            object: nil
        )
        NotificationCenter.default.removeObserver(
            self,
            name: NSWindow.didChangeScreenNotification,
            object: nil
        )
        NotificationCenter.default.removeObserver(
            self,
            name: NSWindow.didChangeOcclusionStateNotification,
            object: nil
        )
        NotificationCenter.default.removeObserver(self, name: NSApplication.didHideNotification, object: nil)
        NotificationCenter.default.removeObserver(self, name: NSApplication.didUnhideNotification, object: nil)
    }

    override open func setFrameSize(_ newSize: NSSize) {
        super.setFrameSize(newSize)
        core.fitToSize()
    }

    override open func layout() {
        super.layout()
        core.fitToSize()
    }

    override open func viewDidChangeBackingProperties() {
        super.viewDidChangeBackingProperties()
        core.synchronizeDisplayID()
        updateLayerScale()
        core.fitToSize()
    }

    public func fitToSize() {
        core.fitToSize()
    }

    /// Ghostty draws one frame on the main thread when its layer's bounds or scale change, so a
    /// terminal lands at its new size in the frame of the change.
    func updateLayerScale() {
        let scale = core.scaleFactor()
        guard let layer, layer.contentsScale != scale else { return }
        layer.contentsScale = scale
        if surface != nil {
            layer.setNeedsDisplay()
        }
    }

    override open func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        updateColorScheme()
    }

    func updateColorScheme() {
        let scheme: TerminalColorScheme = switch effectiveAppearance.bestMatch(from: [.aqua, .darkAqua]) {
        case .darkAqua: .dark
        default: .light
        }
        surface?.setColorScheme(scheme.ghosttyValue)
        guard configuration?.hasSurfaceConfiguration != true else { return }
        controller?.setColorScheme(scheme)
    }
}
#endif
