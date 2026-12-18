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
            rebuildIfReady(controllerChanged: true)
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
    private(set) var bridge = TerminalCallbackBridge()
    private var attachment: (session: InMemoryTerminalSession, surface: TerminalSurfaceAttachment)?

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
    var onMouseShapeChange: ((ghostty_action_mouse_shape_e) -> Void)?
    var onMouseVisibilityChange: ((Bool) -> Void)?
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

    func rebuildIfReady(controllerChanged: Bool = false) {
        if surface != nil, !controllerChanged, !hasValidViewSize {
            pendingRebuild = true
            let size = viewSize()
            TerminalDebugLog.log(
                .lifecycle,
                "surface kept: view size temporarily invalid \(String(format: "%.2f", size.width))x\(String(format: "%.2f", size.height))"
            )
            return
        }
        pendingRebuild = false

        freeSurface()
        guard surface == nil else { return }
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
        let bridge = TerminalCallbackBridge(delegate: delegate)
        bridge.hasFocus = isSurfaceFocused
        bridge.onCellSizeChange = { [weak self] width, height in
            self?.handleCellSizeChange(width: width, height: height)
        }
        bridge.onMouseShapeChange = onMouseShapeChange
        bridge.onMouseVisibilityChange = onMouseVisibilityChange
        self.bridge = bridge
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

        let session = configuration.session
        let attached = session.attach(rawSurface, onScreenChange: onScreenChange) { raw in
            ghostty_surface_free(raw)
            controller.remove(bridge)
        }
        attachment = (session, attached)
        let newSurface = TerminalSurface(rawSurface)
        surface = newSurface
        synchronizeDisplayID(on: newSurface)
        guard surface === newSurface else { return }
        let visible = effectiveSurfaceVisible
        newSurface.setOcclusion(visible)
        lastReportedOcclusion = visible
        applyFocus(newSurface, effectiveSurfaceFocused)
        guard surface === newSurface else { return }
        TerminalDebugLog.log(.lifecycle, "surface rebuild succeeded")
        synchronizeMetrics()
        guard surface === newSurface, session.shows(rawSurface) else { return }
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
        guard let surface else { return }
        TerminalDebugLog.log(.lifecycle, "tear down surface")
        pendingRebuild = false
        if let attachment {
            attachment.session.clearSurface(ifMatches: attachment.surface.rawValue)
        }
        bridge.detach()
        surface.setFocus(false)
        surface.setOcclusion(false)
        surface.detach()
        self.surface = nil
        attachment = nil
        lastAppliedScale = nil
        lastAppliedPixelSize = nil
        lastReportedOcclusion = nil
        lastMetrics = nil
        onSurfaceFreed?()
        (delegate as? any TerminalSurfaceLifecycleDelegate)?
            .terminalDidDetachSurface()
    }

    isolated deinit {
        freeSurface()
    }

    private func handleCellSizeChange(width: UInt32, height: UInt32) {
        TerminalDebugLog.log(
            .metrics,
            "cell size changed width=\(width) height=\(height)"
        )
        synchronizeMetrics()
        onCellSizeDidChange?()
    }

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
