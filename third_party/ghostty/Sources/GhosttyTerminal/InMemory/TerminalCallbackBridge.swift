import Foundation
import GhosttyKit

enum TerminalActionSnapshot: Sendable {
    case cellSize(width: UInt32, height: UInt32)
    case openURL(kind: TerminalOpenURLKind, url: String)
    case mouseOverLink(String?)
    case selectionChanged
    case mouseShape(ghostty_action_mouse_shape_e)
    case mouseVisibility(visible: Bool)
    case unsupported(String)
}

@MainActor
final class TerminalCallbackBridge {
    weak var delegate: (any TerminalSurfaceViewDelegate)?
    nonisolated(unsafe) var rawSurface: ghostty_surface_t?
    nonisolated(unsafe) var hasFocus = false
    nonisolated(unsafe) weak var session: InMemoryTerminalSession?
    var onCellSizeChange: ((UInt32, UInt32) -> Void)?
    var onSelectionChanged: (() -> Void)?
    var onMouseShapeChange: ((ghostty_action_mouse_shape_e) -> Void)?
    var onMouseVisibilityChange: ((Bool) -> Void)?
    var surfaceConfig: ghostty_config_t?
    var hoverLink: String?
    var managedConfigURL: URL?
    private var droppedPaste: DroppedPaste?

    private enum DroppedPaste {
        case pasting
        case declined
    }

    init(delegate: (any TerminalSurfaceViewDelegate)? = nil) {
        self.delegate = delegate
    }

    /// Returns false when Ghostty's paste protection found the dropped text unsafe and it was declined.
    func pasteDropped(_ paste: () -> Void) -> Bool {
        droppedPaste = .pasting
        defer { droppedPaste = nil }
        paste()
        return droppedPaste == .pasting
    }

    func declineDroppedPaste() -> Bool {
        guard droppedPaste != nil else { return false }
        droppedPaste = .declined
        return true
    }

    func clearSurfaceConfig() {
        if let surfaceConfig {
            ghostty_config_free(surfaceConfig)
            self.surfaceConfig = nil
        }
        if let managedConfigURL {
            try? FileManager.default.removeItem(at: managedConfigURL)
            self.managedConfigURL = nil
        }
    }

    func pasteFiles(_ files: TerminalFiles) {
        (delegate as? any TerminalSurfacePasteDelegate)?.terminalDidPasteFiles(files)
    }

    func pastePicture(_ picture: Data) {
        (delegate as? any TerminalSurfacePasteDelegate)?.terminalDidPastePicture(picture)
    }

    func askToShareClipboard() {
        guard let delegate = delegate as? any TerminalSurfaceClipboardReadDelegate else { return }
        delegate.terminalDidRequestClipboardRead { [weak self] allowed in
            // OSC 52 queries wait for a reply, so a denial sends an empty one.
            self?.session?.sendInput(
                terminalClipboardReport(allowed ? TerminalPasteboardContent.plainText() ?? "" : "")
            )
        }
    }

    func handleAction(_ action: TerminalActionSnapshot) {
        switch action {
        case let .cellSize(width, height):
            TerminalDebugLog.log(
                .actions,
                "callback action=cell_size width=\(width) height=\(height)"
            )
            onCellSizeChange?(width, height)

        case let .openURL(kind, url):
            TerminalDebugLog.log(
                .actions,
                "callback action=open_url kind=\(kind) url=\(TerminalDebugLog.describe(url))"
            )
            (delegate as? any TerminalSurfaceOpenURLDelegate)?
                .terminalDidRequestOpenURL(url, kind: kind)

        case let .mouseOverLink(url):
            TerminalDebugLog.log(
                .actions,
                "callback action=mouse_over_link url=\(url.map { TerminalDebugLog.describe($0) } ?? "nil")"
            )

        case .selectionChanged:
            TerminalDebugLog.log(.actions, "callback action=selection_changed")
            onSelectionChanged?()

        case let .mouseShape(shape):
            TerminalDebugLog.log(.actions, "callback action=mouse_shape shape=\(shape.rawValue)")
            onMouseShapeChange?(shape)

        case let .mouseVisibility(visible):
            TerminalDebugLog.log(.actions, "callback action=mouse_visibility visible=\(visible)")
            onMouseVisibilityChange?(visible)

        case let .unsupported(tag):
            TerminalDebugLog.log(.actions, "callback action=\(tag)")
        }
    }
}
