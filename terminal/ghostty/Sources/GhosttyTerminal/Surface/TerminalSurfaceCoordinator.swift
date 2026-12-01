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

    var onPostRender: (() -> Void)?

    private static let minimumFrameInterval: Duration = .seconds(1) / 60

    private var lastMetrics: TerminalViewportMetrics?
    private var isDisplayVisible = true
    private var isApplicationActive = true
    private var isSurfaceFocused = false
    private var pendingImmediateTick = true
    private var lastTick: SuspendingClock.Instant?
    private var tickScheduled = false
    private var pendingRebuild = false

    init() {
        bridge.onCellSizeChange = { [weak self] width, height in
            self?.handleCellSizeChange(width: width, height: height)
        }
        bridge.onRenderRequest = { [weak self] in
            self?.requestImmediateTick()
        }
        bridge.canProcessAppWakeup = { [weak self] in
            self?.canRenderFrame == true
        }
        bridge.onAppWakeup = { [weak self] in
            self?.requestImmediateTick()
        }
    }

    func requestImmediateTick() {
        pendingImmediateTick = true
        scheduleTickIfNeeded()
    }

    func startRendering() {
        scheduleTickIfNeeded()
    }

    func stopRendering() {
        tickScheduled = false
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

        tearDownSurface(removingBridgeFrom: previousController ?? controller)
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
        newSurface.setOcclusion(effectiveSurfaceVisible)
        applyFocus(newSurface, effectiveSurfaceFocused)
        TerminalDebugLog.log(.lifecycle, "surface rebuild succeeded")
        synchronizeMetrics()
        attachInMemorySession(to: rawSurface)
        reportViewport()
        (delegate as? any TerminalSurfaceLifecycleDelegate)?
            .terminalDidAttachSurface(newSurface)
        requestImmediateTick()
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
        requestImmediateTick()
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

        surface.setContentScale(x: scale, y: scale)
        surface.setSize(width: pixelWidth, height: pixelHeight)

        guard let reported = surface.size(),
              reported.cellWidthPixels > 0, reported.cellHeightPixels > 0
        else {
            TerminalDebugLog.log(.metrics, "sync missing grid metrics after resize")
            onMetricsUpdate?()
            return false
        }

        // surface.size() reports the host's grid rather than what fits the view, so recompute
        // the grid from the view dimensions using only the reported cell size.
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
        } else if synchronizeMetrics() {
            requestImmediateTick()
        }
    }

    func setDisplayVisible(_ visible: Bool) {
        guard isDisplayVisible != visible else {
            surface?.setOcclusion(effectiveSurfaceVisible)
            return
        }

        isDisplayVisible = visible
        surface?.setOcclusion(effectiveSurfaceVisible)
        applyEffectiveFocus()

        if canRenderFrame {
            requestImmediateTick()
        } else {
            stopRendering()
        }
    }

    func setApplicationActive(_ active: Bool) {
        guard isApplicationActive != active else {
            if active {
                renderImmediately()
            } else {
                stopRendering()
            }
            return
        }

        isApplicationActive = active
        surface?.setOcclusion(effectiveSurfaceVisible)
        applyEffectiveFocus()

        if active {
            synchronizeMetrics()
            renderImmediately()
        } else {
            stopRendering()
        }
    }

    func tick(at timestamp: SuspendingClock.Instant) {
        guard shouldRenderFrame(at: timestamp) else {
            return
        }
        pendingImmediateTick = false
        lastTick = timestamp
        TerminalDebugLog.log(.render, "tick")
        surface?.refresh()
        surface?.draw()
        onPostRender?()
    }

    func setFocus(_ focused: Bool) {
        isSurfaceFocused = focused
        bridge.hasFocus = focused
        requestImmediateTick()
        TerminalDebugLog.log(.lifecycle, "focus=\(focused)")
        applyEffectiveFocus()
    }

    private func applyEffectiveFocus() {
        if let surface {
            applyFocus(surface, effectiveSurfaceFocused)
        }
    }

    func freeSurface() {
        TerminalDebugLog.log(.lifecycle, "free surface")
        tearDownSurface(removingBridgeFrom: controller)
    }

    deinit {
        MainActor.assumeIsolated {
            tearDownSurface(removingBridgeFrom: controller)
        }
    }

    func attachInMemorySession(to rawSurface: ghostty_surface_t) {
        attachedSession = configuration?.session
        attachedRawSurface = rawSurface
        bridge.session = attachedSession
        attachedSession?.setSurface(rawSurface)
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
        tickScheduled = false
        detachInMemorySession()
        let hadSurface = surface != nil
        surface?.setFocus(false)
        surface?.free()
        surface = nil
        bridge.rawSurface = nil
        lastMetrics = nil
        pendingImmediateTick = true
        lastTick = nil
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
        requestImmediateTick()
        onCellSizeDidChange?()
    }

    private func shouldRenderFrame(at _: SuspendingClock.Instant) -> Bool {
        guard canRenderFrame else {
            return false
        }
        return pendingImmediateTick || lastTick == nil
    }

    private func scheduleTickIfNeeded() {
        guard canRenderFrame else {
            tickScheduled = false
            return
        }
        guard !tickScheduled else {
            return
        }
        tickScheduled = true
        TerminalDebugLog.log(.lifecycle, "tick scheduled")
        let now = SuspendingClock.now
        let delay = lastTick.map { max(.zero, Self.minimumFrameInterval - $0.duration(to: now)) } ?? .zero
        DispatchQueue.main.asyncAfter(deadline: .now() + delay / .seconds(1)) { [weak self] in
            guard let self else { return }
            tickScheduled = false
            tick(at: SuspendingClock.now)
            if pendingImmediateTick {
                scheduleTickIfNeeded()
            }
        }
    }

    private var effectiveSurfaceVisible: Bool {
        isDisplayVisible && isApplicationActive
    }

    /// Ghostty still blinks the cursor on a focused surface while occluded.
    private var effectiveSurfaceFocused: Bool {
        isSurfaceFocused && effectiveSurfaceVisible
    }

    private var canRenderFrame: Bool {
        effectiveSurfaceVisible && isAttached()
    }

    private var hasValidViewSize: Bool {
        let size = viewSize()
        return size.width > 0 && size.height > 0
    }

    private func renderImmediately() {
        guard canRenderFrame else {
            tickScheduled = false
            return
        }

        pendingImmediateTick = true
        tickScheduled = false
        tick(at: SuspendingClock.now)
    }
}
