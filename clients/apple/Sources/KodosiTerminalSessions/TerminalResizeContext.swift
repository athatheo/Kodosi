import Foundation
import KodosiBridge
import KodosiTerminal
import os

@MainActor
struct TerminalResizeContext {
    let sessionId: String
    let commandSink: CommandSink
    let lastResize: ResizeDeliveryState
    let token: TerminalConnectionToken
    let runtimeIncarnationId: String
    let surfaceGeneration: UInt64

    func deliver(_ viewport: TerminalViewport) -> Bool {
        guard token.isActive, !runtimeIncarnationId.isEmpty,
              viewport.columns > 0, viewport.rows > 0, let pixelGeometry = viewport.pixelGeometry
        else { return false }
        let identity = TerminalResizeIdentity(
            requestId: UUIDv7.generate(),
            expectedRuntimeIncarnationId: runtimeIncarnationId,
            subscriptionId: token.subscriptionId,
            subscriptionGeneration: token.subscriptionGeneration,
            surfaceGeneration: surfaceGeneration,
            cols: viewport.columns,
            rows: viewport.rows,
            widthPixels: pixelGeometry.width,
            heightPixels: pixelGeometry.height,
            cellWidthPixels: pixelGeometry.cellWidth,
            cellHeightPixels: pixelGeometry.cellHeight,
        )
        guard lastResize.begin(identity) else { return false }

        let signposter = PerformanceSignposts.terminal
        let signpostID = signposter.makeSignpostID()
        let interval = signposter.beginInterval(
            "resize.deliver",
            id: signpostID,
            "cols=\(viewport.columns) rows=\(viewport.rows)",
        )
        let result = commandSink.sendTerminalResize(sessionId: sessionId, identity: identity)
        let queued = CommandSink.didAcceptSynchronously(result)
        if !queued { lastResize.reject(identity) }
        signposter.endInterval("resize.deliver", interval, "queued=\(queued ? 1 : 0, privacy: .public)")
        return queued
    }
}

extension TerminalViewport {
    struct PixelGeometry: Equatable, Sendable {
        let width: UInt32
        let height: UInt32
        let cellWidth: UInt32
        let cellHeight: UInt32
    }

    var pixelGeometry: PixelGeometry? {
        guard cellWidthPixels > 0,
              cellHeightPixels > 0
        else { return nil }
        return PixelGeometry(
            width: UInt32(columns) * cellWidthPixels,
            height: UInt32(rows) * cellHeightPixels,
            cellWidth: cellWidthPixels,
            cellHeight: cellHeightPixels,
        )
    }
}
