import Foundation
import GhosttyKit
import Synchronization

public final class InMemoryTerminalSession: @unchecked Sendable {
    private static let slowSurfaceWriteThreshold: Duration = .milliseconds(500)

    private let surfaceAccess: InMemoryTerminalSurfaceAccess
    private let screenChange = ScreenChangeSignal()
    private let shownLock = NSLock()
    private var shownSurface: ghostty_surface_t?
    private let lastResize = Mutex<InMemoryTerminalViewport?>(nil)
    private let writeHandler: @Sendable (Data) -> Void
    private let resizeHandler: @Sendable (InMemoryTerminalViewport) -> Void

    public init(
        write: @escaping @Sendable (Data) -> Void,
        resize: @escaping @Sendable (InMemoryTerminalViewport) -> Void
    ) {
        writeHandler = write
        resizeHandler = resize
        surfaceAccess = InMemoryTerminalSurfaceAccess(
            write: Self.writeToSurface,
            hostResize: Self.resizeSurfaceToHost,
            restore: Self.restoreSurfaceCheckpoint,
            screenChanged: { [screenChange] in screenChange.signal() }
        )
    }

    init(
        write: @escaping @Sendable (Data) -> Void,
        resize: @escaping @Sendable (InMemoryTerminalViewport) -> Void,
        surfaceWrite: @escaping InMemoryTerminalSurfaceAccess.Write,
        surfaceHostResize: @escaping InMemoryTerminalSurfaceAccess.HostResize =
            InMemoryTerminalSession.resizeSurfaceToHost,
        surfaceRestore: @escaping InMemoryTerminalSurfaceAccess.Restore =
            InMemoryTerminalSession.restoreSurfaceCheckpoint
    ) {
        writeHandler = write
        resizeHandler = resize
        surfaceAccess = InMemoryTerminalSurfaceAccess(
            write: surfaceWrite,
            hostResize: surfaceHostResize,
            restore: surfaceRestore,
            screenChanged: { [screenChange] in screenChange.signal() }
        )
    }

    func setSurface(
        _ surface: ghostty_surface_t?,
        onScreenChange: (@MainActor @Sendable () -> Void)? = nil
    ) {
        observeScreenChanges(surface == nil ? nil : onScreenChange)
        surfaceAccess.setSurface(surface)
        shownLock.withLock { shownSurface = surface }
        TerminalDebugLog.log(
            .lifecycle,
            "in-memory session surface=\(surface == nil ? "nil" : "set")"
        )
    }

    func observeScreenChanges(_ handler: (@MainActor @Sendable () -> Void)?) {
        screenChange.setHandler(handler)
    }

    func clearSurface(ifMatches expectedSurface: ghostty_surface_t?) {
        guard surfaceAccess.clearSurface(ifMatches: expectedSurface) else {
            TerminalDebugLog.log(
                .lifecycle,
                "in-memory session clear skipped expected=\(expectedSurface == nil ? "nil" : "set") current=\(surfaceAccess.currentSurface == nil ? "nil" : "set")"
            )
            return
        }

        shownLock.withLock {
            if shownSurface == expectedSurface {
                shownSurface = nil
            }
        }
        screenChange.setHandler(nil)
        TerminalDebugLog.log(.lifecycle, "in-memory session surface=nil matched")
    }

    var currentSurface: ghostty_surface_t? {
        surfaceAccess.currentSurface
    }

    func shows(_ surface: ghostty_surface_t?) -> Bool {
        guard let surface else { return false }
        return shownLock.withLock { shownSurface == surface }
    }

    public var viewport: InMemoryTerminalViewport? {
        lastResize.withLock { $0 }
    }

    public func readViewportText() -> String? {
        surfaceAccess.withCurrentSurface { surface in
            let topLeft = ghostty_point_s(
                tag: GHOSTTY_POINT_VIEWPORT,
                coord: GHOSTTY_POINT_COORD_TOP_LEFT,
                x: 0,
                y: 0
            )
            let bottomRight = ghostty_point_s(
                tag: GHOSTTY_POINT_VIEWPORT,
                coord: GHOSTTY_POINT_COORD_BOTTOM_RIGHT,
                x: 0,
                y: 0
            )
            let selection = ghostty_selection_s(
                top_left: topLeft,
                bottom_right: bottomRight,
                rectangle: false
            )

            var out = ghostty_text_s()
            guard ghostty_surface_read_text(surface, selection, &out) else {
                return nil
            }
            defer { ghostty_surface_free_text(surface, &out) }

            guard let textPtr = out.text, out.text_len > 0 else {
                return ""
            }
            let bytes = UnsafeBufferPointer(start: textPtr, count: Int(out.text_len))
                .map { UInt8(bitPattern: $0) }
            return String(decoding: bytes, as: UTF8.self)
        } ?? nil
    }

    func updateViewport(_ size: TerminalGridMetrics) {
        TerminalDebugLog.log(.metrics, "in-memory viewport update \(size.debugSummary)")
        dispatchResize(InMemoryTerminalViewport(
            columns: size.columns,
            rows: size.rows,
            widthPixels: size.widthPixels,
            heightPixels: size.heightPixels,
            cellWidthPixels: size.cellWidthPixels,
            cellHeightPixels: size.cellHeightPixels
        ))
    }

    @discardableResult
    public func receive(_ data: Data) -> Bool {
        guard surfaceAccess.enqueueWrite(data) else {
            TerminalDebugLog.log(
                .output,
                "terminal <- host dropped \(TerminalDebugLog.describe(data))"
            )
            return false
        }

        TerminalDebugLog.log(
            .output,
            "terminal <- host \(TerminalDebugLog.describe(data))"
        )
        return true
    }

    @discardableResult
    public func applyHostResize(_ viewport: InMemoryTerminalViewport) -> Bool {
        guard surfaceAccess.enqueueHostResize(viewport) else {
            TerminalDebugLog.log(
                .metrics,
                "host resize dropped cols=\(viewport.columns) rows=\(viewport.rows)"
            )
            return false
        }
        TerminalDebugLog.log(
            .metrics,
            "host resize queued cols=\(viewport.columns) rows=\(viewport.rows) cell=\(viewport.cellWidthPixels)x\(viewport.cellHeightPixels)"
        )
        return true
    }

    @discardableResult
    public func restoreCheckpointSynchronously(_ data: Data, console: Bool) -> Bool {
        restoreCheckpointSynchronously(data.span, console: console, maximumBytes: 8 * 1024 * 1024)
    }

    /// The host lends the snapshot until restore returns. Its image budget is independent of queued writes.
    @discardableResult
    public func restoreCheckpointSynchronously(_ snapshot: Span<UInt8>, console: Bool, maximumBytes: Int) -> Bool {
        let restored = !snapshot.isEmpty && snapshot.count <= maximumBytes
            && surfaceAccess.restoreCheckpointSynchronously(snapshot, console: console)
        TerminalDebugLog.log(
            .lifecycle,
            "terminal checkpoint \(restored ? "restored" : "rejected") bytes=\(snapshot.count)"
        )
        return restored
    }

    @discardableResult
    public func receive(_ string: String) -> Bool {
        guard let data = string.data(using: .utf8) else { return false }
        return receive(data)
    }

    public func sendInput(_ data: Data) {
        TerminalDebugLog.log(
            .input,
            "host <- direct input \(TerminalDebugLog.describe(data))"
        )
        writeHandler(data)
    }

    static let receiveBufferCallback: ghostty_surface_receive_buffer_cb = { userdata, ptr, len in
        guard let userdata,
              len <= InMemoryTerminalSurfaceAccess.maximumPendingWriteBytes
        else {
            TerminalDebugLog.log(.input, "terminal callback payload rejected bytes=\(len)")
            return
        }
        let bridge = Unmanaged<TerminalCallbackBridge>
            .fromOpaque(userdata)
            .takeUnretainedValue()
        guard let session = bridge.session else { return }
        let data = Data(bytes: ptr, count: len)
        guard session.shows(bridge.rawSurface) else {
            TerminalDebugLog.log(
                .input,
                "host <- terminal dropped from a view that does not show it \(TerminalDebugLog.describe(data))"
            )
            return
        }
        TerminalDebugLog.log(
            .input,
            "host <- terminal \(TerminalDebugLog.describe(data))"
        )
        session.writeHandler(data)
    }

    static let receiveResizeCallback: ghostty_surface_receive_resize_cb = { userdata, cols, rows, widthPx, heightPx in
        guard userdata != nil else { return }
        TerminalDebugLog.log(
            .metrics,
            "view resize observed, the host sets the grid cols=\(cols) rows=\(rows) pixels=\(widthPx)x\(heightPx)"
        )
    }

    private func dispatchResize(_ resize: InMemoryTerminalViewport) {
        let (mergedResize, changed) = lastResize.withLock { last in
            let merged = Self.mergedResize(resize, last: last)
            guard merged != last else { return (merged, false) }
            last = merged
            return (merged, true)
        }
        guard changed else {
            TerminalDebugLog.log(
                .metrics,
                "resize unchanged cols=\(mergedResize.columns) rows=\(mergedResize.rows) pixels=\(mergedResize.widthPixels)x\(mergedResize.heightPixels) cell=\(mergedResize.cellWidthPixels)x\(mergedResize.cellHeightPixels)"
            )
            return
        }

        TerminalDebugLog.log(
            .metrics,
            "resize dispatched cols=\(mergedResize.columns) rows=\(mergedResize.rows) pixels=\(mergedResize.widthPixels)x\(mergedResize.heightPixels) cell=\(mergedResize.cellWidthPixels)x\(mergedResize.cellHeightPixels)"
        )
        resizeHandler(mergedResize)
    }

    private static func mergedResize(
        _ resize: InMemoryTerminalViewport,
        last lastResize: InMemoryTerminalViewport?
    ) -> InMemoryTerminalViewport {
        guard let lastResize else { return resize }

        return InMemoryTerminalViewport(
            columns: resize.columns,
            rows: resize.rows,
            widthPixels: resize.widthPixels == 0 ? lastResize.widthPixels : resize.widthPixels,
            heightPixels: resize.heightPixels == 0 ? lastResize.heightPixels : resize.heightPixels,
            cellWidthPixels: resize.cellWidthPixels == 0 ? lastResize.cellWidthPixels : resize.cellWidthPixels,
            cellHeightPixels: resize.cellHeightPixels == 0 ? lastResize.cellHeightPixels : resize.cellHeightPixels
        )
    }

    func waitForPendingOutput() {
        surfaceAccess.waitForPendingOutput()
    }

    private static func writeToSurface(_ surface: ghostty_surface_t, _ data: Data) {
        let duration = SuspendingClock().measure {
            data.withUnsafeBytes { buffer in
                guard let ptr = buffer.baseAddress?.assumingMemoryBound(to: UInt8.self) else {
                    return
                }
                ghostty_surface_write_buffer(surface, ptr, UInt(buffer.count))
            }
        }
        if duration >= slowSurfaceWriteThreshold {
            TerminalDebugLog.log(
                .output,
                "surface write slow bytes=\(data.count) duration=\(String(format: "%.3f", duration / .seconds(1)))s"
            )
        }
    }

    private static func resizeSurfaceToHost(
        _ surface: ghostty_surface_t,
        _ viewport: InMemoryTerminalViewport
    ) -> Bool {
        ghostty_surface_host_resize(
            surface,
            viewport.columns,
            viewport.rows,
            viewport.cellWidthPixels,
            viewport.cellHeightPixels
        ) == GHOSTTY_RESULT_SUCCESS
    }

    private static func restoreSurfaceCheckpoint(
        _ surface: ghostty_surface_t,
        _ snapshot: Span<UInt8>,
        _ console: Bool
    ) -> Bool {
        snapshot.withUnsafeBufferPointer { buffer in
            ghostty_surface_checkpoint_restore(surface, buffer.baseAddress, buffer.count, !console) == GHOSTTY_RESULT_SUCCESS
        }
    }
}

private final class ScreenChangeSignal: Sendable {
    private struct State {
        var handler: (@MainActor @Sendable () -> Void)?
        var scheduled = false
    }

    private let state = Mutex(State())

    func setHandler(_ handler: (@MainActor @Sendable () -> Void)?) {
        state.withLock { $0.handler = handler }
    }

    func signal() {
        let schedules = state.withLock { state in
            guard state.handler != nil, !state.scheduled else { return false }
            state.scheduled = true
            return true
        }
        guard schedules else { return }
        DispatchQueue.main.async { [self] in
            let handler = state.withLock { state in
                state.scheduled = false
                return state.handler
            }
            MainActor.assumeIsolated { handler?() }
        }
    }
}
