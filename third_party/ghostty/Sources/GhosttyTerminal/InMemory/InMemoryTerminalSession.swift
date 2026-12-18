import Foundation
import GhosttyKit
import Synchronization

public final class InMemoryTerminalSession: @unchecked Sendable {
    private static let slowSurfaceWriteThreshold: Duration = .milliseconds(500)

    private let surfaceAccess: InMemoryTerminalSurfaceAccess
    private let lastResize = Mutex<TerminalGridMetrics?>(nil)
    private let writeHandler: @Sendable (Data) -> Void
    private let resizeHandler: @Sendable (TerminalGridMetrics, UInt64) -> Void

    public convenience init(
        write: @escaping @Sendable (Data) -> Void,
        resize: @escaping @Sendable (TerminalGridMetrics, UInt64) -> Void
    ) {
        self.init(write: write, resize: resize, surfaceWrite: Self.writeToSurface)
    }

    init(
        write: @escaping @Sendable (Data) -> Void,
        resize: @escaping @Sendable (TerminalGridMetrics, UInt64) -> Void,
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
            restore: surfaceRestore
        )
    }

    func attach(
        _ surface: ghostty_surface_t,
        onScreenChange: (@MainActor @Sendable () -> Void)?,
        release: @escaping @MainActor @Sendable (ghostty_surface_t) -> Void
    ) -> TerminalSurfaceAttachment {
        surfaceAccess.attach(surface, onScreenChange: onScreenChange, release: release)
    }

    func observeScreenChanges(_ handler: (@MainActor @Sendable () -> Void)?) {
        surfaceAccess.observeScreenChanges(handler)
    }

    func clearSurface(ifMatches expectedSurface: ghostty_surface_t) {
        surfaceAccess.clearSurface(ifMatches: expectedSurface)
    }

    var currentSurface: ghostty_surface_t? {
        surfaceAccess.currentSurface
    }

    public var surfaceGeneration: UInt64 {
        surfaceAccess.surfaceGeneration
    }

    func shows(_ surface: ghostty_surface_t?) -> Bool {
        guard let surface else { return false }
        return currentSurface == surface
    }

    public var viewport: TerminalGridMetrics? {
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
        let changed = lastResize.withLock { last in
            guard size != last else { return false }
            last = size
            return true
        }
        guard changed else { return }
        TerminalDebugLog.log(.metrics, "in-memory viewport update \(size.debugSummary)")
        resizeHandler(size, surfaceGeneration)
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
    public func applyHostResize(_ viewport: TerminalGridMetrics) -> Bool {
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

    /// The host lends the snapshot on its output thread until restore returns.
    /// Return the generation actually restored, even if the view has since changed.
    @discardableResult
    public func restoreCheckpointSynchronously(_ snapshot: Span<UInt8>, console: Bool, maximumBytes: Int) -> UInt64? {
        guard !snapshot.isEmpty, snapshot.count <= maximumBytes else { return nil }
        let restored = surfaceAccess.restoreCheckpointSynchronously(snapshot, console: console)
        TerminalDebugLog.log(
            .lifecycle,
            "terminal checkpoint \(restored == nil ? "rejected" : "restored") bytes=\(snapshot.count)"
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
        guard let session = bridge.currentSession else { return }
        let data = Data(bytes: ptr, count: len)
        TerminalDebugLog.log(
            .input,
            "host <- terminal \(TerminalDebugLog.describe(data))"
        )
        session.writeHandler(data)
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
        _ viewport: TerminalGridMetrics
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
