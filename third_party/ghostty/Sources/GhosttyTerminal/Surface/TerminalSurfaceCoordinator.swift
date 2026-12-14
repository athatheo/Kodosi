import Foundation
import GhosttyKit

@MainActor
final class TerminalSurfaceCoordinator {
    weak var delegate: (any TerminalSurfaceViewDelegate)? {
        didSet { bridge.delegate = delegate }
    }

    var controller: TerminalController? {
        didSet {
            guard controller !== oldValue else { return }
            rebuildIfReady(removingBridgeFrom: oldValue)
        }
    }

    var configuration: TerminalSurfaceOptions? {
        didSet {
            switch (oldValue, configuration) {
            case (nil, nil):
                return
            case let (old?, new?) where new.isEquivalent(to: old):
                return
            case let (old?, new?) where !new.requiresSurfaceRebuild(comparedTo: old):
                applySurfaceConfiguration()
            default:
                rebuildIfReady()
            }
        }
    }

    var surface: TerminalSurface?
    let bridge = TerminalCallbackBridge()
    private var attachedSession: InMemoryTerminalSession?
    private var attachedRawSurface: ghostty_surface_t?

    var isAttached: () -> Bool = { false }
    var displayIDProvider: () -> UInt32? = { nil }
    var applyDisplayID: (TerminalSurface, UInt32) -> Void = { surface, displayID in
        surface.setDisplayID(displayID)
    }

    var applyFocus: (TerminalSurface, Bool) -> Void = { surface, focused in
        surface.setFocus(focused)
    }

    var scaleFactor: () -> Double = { 2.0 }
    var viewSize: () -> (width: Double, height: Double) = { (0, 0) }
    var platformSetup: ((inout ghostty_surface_config_s) -> Void)?
    var onMetricsUpdate: (() -> Void)?
    var onCellSizeDidChange: (() -> Void)?
    var onSurfaceFreed: (() -> Void)?
    var onScreenChange: (@MainActor @Sendable () -> Void)?

    private var lastMetrics: TerminalViewportMetrics?
    private var lastAppliedScale: Double?
    private var lastAppliedPixelSize: (UInt32, UInt32)?
    private var lastReportedOcclusion: Bool?
    private(set) var isDisplayVisible = true
    private(set) var isWindowVisible = true
    private var isSurfaceFocused = false
    private var pendingRebuild = false

    init() {
        bridge.onCellSizeChange = { [weak self] width, height in
            self?.handleCellSizeChange(width: width, height: height)
        }
    }

    func rebuildIfReady(removingBridgeFrom previousController: TerminalController? = nil) {
        if surface != nil, previousController == nil, !hasValidViewSize {
            pendingRebuild = true
            let size = viewSize()
            TerminalDebugLog.log(
                .lifecycle,
                "surface kept: view size temporarily invalid \(String(format: "%.2f", size.width))x\(String(format: "%.2f", size.height))"
            )
            return
        }
        pendingRebuild = false

        if surface != nil || attachedSession != nil {
            tearDownSurface(removingBridgeFrom: previousController ?? controller)
        } else {
            (previousController ?? controller)?.remove(bridge)
        }
        guard let controller else {
            TerminalDebugLog.log(.lifecycle, "surface rebuild skipped: missing controller")
            return
        }
        guard let configuration else {
            TerminalDebugLog.log(.lifecycle, "surface rebuild skipped: missing session")
            return
        }
        guard isAttached() else {
            TerminalDebugLog.log(.lifecycle, "surface rebuild skipped: view detached")
            return
        }
        guard hasValidViewSize else {
            let size = viewSize()
            TerminalDebugLog.log(
                .lifecycle,
                "surface rebuild skipped: invalid view size=\(String(format: "%.2f", size.width))x\(String(format: "%.2f", size.height))"
            )
            return
        }

        let scale = scaleFactor()
        TerminalDebugLog.log(
            .lifecycle,
            "surface rebuild scale=\(String(format: "%.2f", scale)) \(configuration.debugSummary)"
        )
        let rawSurface = controller.createSurface(
            bridge: bridge,
            configuration: configuration,
            platformSetup: { [self] config in
                platformSetup?(&config)
                config.scale_factor = scale
            }
        )
        guard let rawSurface else {
            TerminalDebugLog.log(.lifecycle, "surface rebuild failed")
            return
        }

        let newSurface = TerminalSurface(rawSurface)
        surface = newSurface
        synchronizeDisplayID(on: newSurface)
        let visible = effectiveSurfaceVisible
        newSurface.setOcclusion(visible)
        lastReportedOcclusion = visible
        applyFocus(newSurface, effectiveSurfaceFocused)
        TerminalDebugLog.log(.lifecycle, "surface rebuild succeeded")
        synchronizeMetrics()
        attachInMemorySession(to: rawSurface)
        reportViewport()
        (delegate as? any TerminalSurfaceLifecycleDelegate)?
            .terminalDidAttachSurface(newSurface)
    }

    private func applySurfaceConfiguration() {
        guard let controller,
              let configuration,
              let rawSurface = surface?.rawValue
        else { return }
        guard controller.updateSurface(
            rawSurface,
            bridge: bridge,
            configuration: configuration
        ) else { return }
        synchronizeMetrics()
    }

    func synchronizeDisplayID(on target: TerminalSurface? = nil) {
        guard let target = target ?? surface else {
            TerminalDebugLog.log(.lifecycle, "display sync skipped: missing surface")
            return
        }
        guard let displayID = displayIDProvider(), displayID != 0 else {
            TerminalDebugLog.log(.lifecycle, "display sync skipped: missing display ID")
            return
        }
        applyDisplayID(target, displayID)
    }

    @discardableResult
    func synchronizeMetrics() -> Bool {
        if pendingRebuild, hasValidViewSize {
            pendingRebuild = false
            rebuildIfReady()
            return true
        }

        guard let surface else {
            TerminalDebugLog.log(.metrics, "synchronizeMetrics skipped: missing surface")
            return false
        }

        let scale = scaleFactor()
        let size = viewSize()
        guard size.width > 0, size.height > 0 else {
            TerminalDebugLog.log(
                .metrics,
                "synchronizeMetrics skipped: invalid view size=\(String(format: "%.2f", size.width))x\(String(format: "%.2f", size.height))"
            )
            return false
        }

        let pixelWidth = UInt32((size.width * scale).rounded(.down))
        let pixelHeight = UInt32((size.height * scale).rounded(.down))
        guard pixelWidth > 0, pixelHeight > 0 else {
            TerminalDebugLog.log(
                .metrics,
                "synchronizeMetrics skipped: invalid pixel size=\(pixelWidth)x\(pixelHeight)"
            )
            return false
        }

        TerminalDebugLog.log(
            .metrics,
            "sync view=\(String(format: "%.2f", size.width))x\(String(format: "%.2f", size.height)) scale=\(String(format: "%.2f", scale)) pixels=\(pixelWidth)x\(pixelHeight)"
        )

        if lastAppliedScale != scale {
            surface.setContentScale(x: scale, y: scale)
            lastAppliedScale = scale
        }
        if lastAppliedPixelSize?.0 != pixelWidth || lastAppliedPixelSize?.1 != pixelHeight {
            surface.setSize(width: pixelWidth, height: pixelHeight)
            lastAppliedPixelSize = (pixelWidth, pixelHeight)
        }

        guard let reported = surface.size(),
              reported.cellWidthPixels > 0, reported.cellHeightPixels > 0
        else {
            TerminalDebugLog.log(.metrics, "sync missing grid metrics after resize")
            onMetricsUpdate?()
            return false
        }

        // surface.size() gives the host's grid, not the view's, so only its cell size is used.
        let surfaceSize = (configuration?.terminalConfiguration ?? TerminalConfiguration()).grid(
            widthPixels: pixelWidth,
            heightPixels: pixelHeight,
            scale: scale,
            cellWidthPixels: reported.cellWidthPixels,
            cellHeightPixels: reported.cellHeightPixels
        )
        let metrics = TerminalViewportMetrics(surfaceSize: surfaceSize, scale: scale)
        guard metrics != lastMetrics else {
            TerminalDebugLog.log(
                .metrics,
                "sync unchanged \(metrics.debugSummary)"
            )
            onMetricsUpdate?()
            return false
        }

        lastMetrics = metrics
        TerminalDebugLog.log(.metrics, "sync updated \(metrics.debugSummary)")
        reportViewport()
        onMetricsUpdate?()
        return true
    }

    private func reportViewport() {
        guard let surfaceSize = lastMetrics?.surfaceSize,
              let session = configuration?.session
        else { return }
        guard session.shows(surface?.rawValue) else {
            TerminalDebugLog.log(.metrics, "size kept: this view does not show the terminal")
            return
        }
        session.updateViewport(surfaceSize)
        (delegate as? any TerminalSurfaceGridResizeDelegate)?
            .terminalDidResize(surfaceSize)
    }

    func fitToSize() {
        if surface == nil {
            rebuildIfReady()
        } else {
            synchronizeMetrics()
        }
    }

    func setDisplayVisible(_ visible: Bool) {
        guard isDisplayVisible != visible else { return }
        isDisplayVisible = visible
        applyVisibility()
    }

    func setWindowVisible(_ visible: Bool) {
        guard isWindowVisible != visible else { return }
        isWindowVisible = visible
        if visible {
            synchronizeMetrics()
        }
        applyVisibility()
    }

    func setFocus(_ focused: Bool) {
        isSurfaceFocused = focused
        bridge.hasFocus = focused
        TerminalDebugLog.log(.lifecycle, "focus=\(focused)")
        applyEffectiveFocus()
    }

    private func applyVisibility() {
        guard let surface else { return }
        let visible = effectiveSurfaceVisible
        if lastReportedOcclusion != visible {
            lastReportedOcclusion = visible
            surface.setOcclusion(visible)
        }
        applyFocus(surface, effectiveSurfaceFocused)
    }

    private func applyEffectiveFocus() {
        if let surface {
            applyFocus(surface, effectiveSurfaceFocused)
        }
    }

    func freeSurface() {
        if surface != nil || attachedSession != nil {
            TerminalDebugLog.log(.lifecycle, "free surface")
            tearDownSurface(removingBridgeFrom: controller)
        } else {
            controller?.remove(bridge)
        }
    }

    deinit {
        MainActor.assumeIsolated {
            if surface != nil || attachedSession != nil {
                tearDownSurface(removingBridgeFrom: controller)
            } else {
                controller?.remove(bridge)
            }
        }
    }

    func attachInMemorySession(to rawSurface: ghostty_surface_t) {
        attachedSession = configuration?.session
        attachedRawSurface = rawSurface
        bridge.session = attachedSession
        attachedSession?.setSurface(rawSurface, onScreenChange: onScreenChange)
    }

    private func detachInMemorySession() {
        attachedSession?.clearSurface(ifMatches: attachedRawSurface)
        bridge.session = nil
        attachedSession = nil
        attachedRawSurface = nil
    }

    private func tearDownSurface(removingBridgeFrom controller: TerminalController?) {
        TerminalDebugLog.log(.lifecycle, "tear down surface")
        pendingRebuild = false
        detachInMemorySession()
        let hadSurface = surface != nil
        surface?.setFocus(false)
        surface?.free()
        surface = nil
        lastAppliedScale = nil
        lastAppliedPixelSize = nil
        lastReportedOcclusion = nil
        bridge.rawSurface = nil
        lastMetrics = nil
        controller?.remove(bridge)
        if hadSurface {
            onSurfaceFreed?()
            (delegate as? any TerminalSurfaceLifecycleDelegate)?
                .terminalDidDetachSurface()
        }
    }

    private func handleCellSizeChange(width: UInt32, height: UInt32) {
        TerminalDebugLog.log(
            .metrics,
            "cell size changed width=\(width) height=\(height)"
        )
        synchronizeMetrics()
        onCellSizeDidChange?()
    }

    /// An occluded Ghostty surface stops drawing and frees its GPU memory.
    private var effectiveSurfaceVisible: Bool {
        isDisplayVisible && isWindowVisible
    }

    private var effectiveSurfaceFocused: Bool {
        isSurfaceFocused && effectiveSurfaceVisible
    }

    private var hasValidViewSize: Bool {
        let size = viewSize()
        return size.width > 0 && size.height > 0
    }
}
